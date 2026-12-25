//! `kgdiff mcp`: a Model Context Protocol server on stdin and stdout, for an AI agent to review
//! the graph edits it makes. **Experimental**: its tools, their arguments and their results may
//! change in a minor release.
//!
//! The protocol is MCP 2026-07-28 (<https://modelcontextprotocol.io/specification/2026-07-28>),
//! served as a "dual-era" server (`basic/versioning`, "Backward Compatibility with
//! Initialization-Based Versions"):
//!
//! - A request whose `params._meta` carries `io.modelcontextprotocol/protocolVersion` is served
//!   statelessly by 2026-07-28: no handshake, `server/discover`, `resultType` on every result,
//!   `ttlMs` and `cacheScope` on cacheable ones, and error -32022 for a version it does not
//!   support.
//! - An `initialize` request selects the legacy revisions instead, for the rest of the process:
//!   2025-11-25, 2025-06-18, 2025-03-26 or 2024-11-05, whichever the client asks for (else
//!   2025-11-25), then `notifications/initialized`, `ping`, `tools/list` and `tools/call`.
//!
//! The stdio transport: one JSON-RPC message per line, UTF-8, no batches; stdout carries
//! protocol messages only, and the server's own messages go to stderr. It ends when stdin
//! closes. Requests are answered one at a time, in order, so a `notifications/cancelled` always
//! arrives after its answer and is ignored. The server never sends requests of its own (no
//! roots, sampling or elicitation).
//!
//! Three tools, all built on the command line's own pipeline: `diff_graphs` (the Markdown of
//! `kgdiff --markdown` and the counts of `--json`'s `stats`), `list_changes` (`--json`'s hunks,
//! a page at a time) and `write_report` (the HTML report of `-o`). Their arguments become a
//! `kgdiff <before> <after>` command line, so the options take the values, defaults and checks
//! of the flags of the same name; inputs keep the size limit (`KGDIFF_MAX_INPUT`), gzip and
//! encoding handling of `read_input`, relative paths resolve against the working directory, and
//! nothing touches the network. A side passed as text (`before_text`, `after_text`) goes on the
//! command line under that name, and the tool's io serves the text when the pipeline reads it:
//! nothing is written to disk. A failing call is a tool result with `isError`, which the agent
//! can read and act on, not a protocol error.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use kgdiff_core::js::{Object, Value, json};
use kgdiff_core::model::{Hunk, HunkKind, ReplayPhase, UnionId};
use kgdiff_core::{DeltaOp, DiffResult, Locale, format_hunk};
use kgdiff_report::markdown::MARKDOWN_HUNK_LIMIT;
use kgdiff_report::{MarkdownOptions, Painter, render_markdown};

use crate::VERSION;
use crate::args::{Command, DiffCommandOptions, Format, STDIO, parse_command_line};
use crate::commands::{read_and_diff, run_diff_with_match_hint};
use crate::errors::{CliResult, Failure, bug_report_url, format_error};
use crate::inputs::{max_input_bytes, resolve_path};
use crate::io::{CliIo, Env, FileStat, StdinError, ViewerBundle, ViewerMissing};
use crate::output::OutputContext;
use crate::paths;

/// The protocol revision a request names in its `_meta` (MCP 2026-07-28).
pub const PROTOCOL_VERSION: &str = "2026-07-28";
/// The revisions with an `initialize` handshake, newest first; the first is what a client that
/// asks for another one gets.
pub const LEGACY_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The longest message read: requests name files, or carry small graphs as text.
const MAX_MESSAGE_BYTES: u64 = 4 * 1024 * 1024;
/// `list_changes`: hunks per page by default, and at most.
const PAGE_DEFAULT: usize = 50;
const PAGE_MAX: usize = 200;
/// How long a client may cache `server/discover` and `tools/list`: the tools change only with
/// the binary.
const TTL_MS: usize = 3_600_000;

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const UNSUPPORTED_PROTOCOL_VERSION: i32 = -32022;

const INSTRUCTIONS: &str = "kgdiff compares two versions of a knowledge graph file (JSON, \
JSON-LD, Turtle, N-Triples, N-Quads, TriG, RDF/XML, OBO, GraphML, GEXF; gzip too) and names \
merges, splits, moves and renames instead of listing triples. Keep a copy of the graph before \
you edit it, then call diff_graphs with both files to check your change and to show the human \
its Markdown summary; call list_changes to read every change as data, a page at a time; call \
write_report when they should look at the interactive report. A small graph can be passed as \
text (before_text, after_text, with a format) instead of a file. Relative paths resolve against \
the directory the server was started in.";

/// A JSON-RPC error: code, message and optional data.
struct RpcError(i32, String, Option<Value>);

fn rpc_error(code: i32, message: impl Into<String>) -> RpcError {
    RpcError(code, message.into(), None)
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Object {
    let mut out = Object::new();
    for (key, value) in entries {
        out.insert(key, value);
    }
    out
}

fn strings(list: &[&str]) -> Value {
    Value::Array(list.iter().map(|s| Value::from(*s)).collect())
}

fn all_versions() -> Value {
    let mut list = vec![PROTOCOL_VERSION];
    list.extend(LEGACY_VERSIONS);
    strings(&list)
}

fn server_info() -> Value {
    Value::Object(object([
        ("name", "kgdiff".into()),
        ("title", "kgdiff".into()),
        ("version", VERSION.into()),
    ]))
}

fn capabilities() -> Value {
    Value::Object(object([("tools", Value::Object(Object::new()))]))
}

fn error_response(id: Value, RpcError(code, message, data): RpcError) -> Value {
    let mut error = object([("code", code.into()), ("message", message.into())]);
    if let Some(data) = data {
        error.insert("data", data);
    }
    Value::Object(object([
        ("jsonrpc", "2.0".into()),
        ("id", id),
        ("error", Value::Object(error)),
    ]))
}

/// Runs the server until stdin closes: exit code 0. Fails only when stdin cannot be read.
///
/// # Errors
///
/// A system error when reading stdin fails.
pub fn serve(io: &mut dyn CliIo) -> CliResult<u8> {
    io.write_stderr(&format!(
        "kgdiff {VERSION} mcp (experimental): serving MCP {PROTOCOL_VERSION} and {} on stdio until stdin closes\n",
        LEGACY_VERSIONS[0]
    ));
    let mut server = Server::default();
    loop {
        let response = match io.read_stdin_line(MAX_MESSAGE_BYTES) {
            Ok(None) => return Ok(0),
            Ok(Some(line)) => server.handle_line(&line, io),
            Err(StdinError::TooLarge) => Some(error_response(
                Value::Null,
                rpc_error(
                    INVALID_REQUEST,
                    "The message is larger than 4 MiB: pass large graphs as file paths, not as text.",
                ),
            )),
            Err(StdinError::Io(error)) => return Err(error.into()),
        };
        if let Some(response) = response {
            let mut line = json::to_string(&response);
            line.push('\n');
            io.write_stdout(&line);
        }
    }
}

/// Each stdio connection owns its comparison cache and negotiated legacy revision.
#[derive(Default)]
struct Server {
    cache: DiffCache,
    legacy: Option<&'static str>,
}

impl Server {
    /// The response to one line, `None` for a notification, a response or a blank line.
    fn handle_line(&mut self, line: &[u8], io: &mut dyn CliIo) -> Option<Value> {
        if line.iter().all(u8::is_ascii_whitespace) {
            return None;
        }
        let Ok(text) = std::str::from_utf8(line) else {
            return Some(error_response(
                Value::Null,
                rpc_error(PARSE_ERROR, "Parse error: messages are UTF-8."),
            ));
        };
        let Ok(message) = json::parse(text) else {
            return Some(error_response(
                Value::Null,
                rpc_error(PARSE_ERROR, "Parse error: not a JSON value."),
            ));
        };
        let Some(m) = message.as_object() else {
            return Some(error_response(
                Value::Null,
                rpc_error(
                    INVALID_REQUEST,
                    "Expected a JSON-RPC message: an object (batches are not supported).",
                ),
            ));
        };
        let id = m.get("id").cloned();
        let id_is_valid = match &id {
            Some(Value::String(_)) => true,
            Some(Value::Number(n)) => n.is_finite() && n.fract() == 0.0,
            _ => false,
        };
        let reply_id = || if id_is_valid { id.clone() } else { None }.unwrap_or(Value::Null);
        if m.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(error_response(
                reply_id(),
                rpc_error(INVALID_REQUEST, "Expected \"jsonrpc\": \"2.0\"."),
            ));
        }
        let Some(method) = m.get("method") else {
            // A response: this server sends no requests, so there is nothing it could answer.
            if m.contains_key("result") || m.contains_key("error") {
                return None;
            }
            return Some(error_response(
                reply_id(),
                rpc_error(INVALID_REQUEST, "Expected a \"method\"."),
            ));
        };
        let Some(method) = method.as_str() else {
            return Some(error_response(
                reply_id(),
                rpc_error(INVALID_REQUEST, "The \"method\" is a string."),
            ));
        };
        let Some(id) = id else {
            // A notification (`notifications/initialized`, `notifications/cancelled`, …): never
            // answered, and none needs anything done.
            return None;
        };
        if !id_is_valid {
            return Some(error_response(
                Value::Null,
                rpc_error(
                    INVALID_REQUEST,
                    "The \"id\" of a request is a string or an integer, not null.",
                ),
            ));
        }
        let params = match m.get("params") {
            None => Object::new(),
            Some(Value::Object(params)) => params.clone(),
            Some(_) => {
                return Some(error_response(
                    id,
                    rpc_error(INVALID_PARAMS, "The \"params\" are an object."),
                ));
            }
        };
        Some(match self.request(method, &params, io) {
            Ok(result) => Value::Object(object([
                ("jsonrpc", "2.0".into()),
                ("id", id),
                ("result", Value::Object(result)),
            ])),
            Err(error) => error_response(id, error),
        })
    }

    fn request(
        &mut self,
        method: &str,
        params: &Object,
        io: &mut dyn CliIo,
    ) -> Result<Object, RpcError> {
        let modern = is_modern(params)?;
        if !modern {
            match method {
                "initialize" => return Ok(self.initialize(params)),
                "ping" => return Ok(Object::new()),
                _ if self.legacy.is_none() => {
                    return Err(rpc_error(
                        INVALID_PARAMS,
                        format!(
                            "Missing params._meta[\"{META_VERSION}\"]: send it with every request \
                             (MCP {PROTOCOL_VERSION}), or open with initialize ({} and earlier).",
                            LEGACY_VERSIONS[0]
                        ),
                    ));
                }
                _ => {}
            }
        }
        let mut result = match method {
            "server/discover" => discover(),
            "tools/list" => tools_list(modern),
            "tools/call" => call_tool(params, io, &mut self.cache)?,
            _ => {
                return Err(rpc_error(
                    METHOD_NOT_FOUND,
                    format!("Method not found: {method}."),
                ));
            }
        };
        if modern {
            result.insert("resultType", "complete");
            let mut meta = Object::new();
            meta.insert(META_SERVER_INFO, server_info());
            result.insert("_meta", meta);
        }
        Ok(result)
    }

    /// `initialize` (legacy): the client's revision when this server has it, else the newest
    /// legacy one, which the client may then refuse.
    fn initialize(&mut self, params: &Object) -> Object {
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let version = LEGACY_VERSIONS
            .iter()
            .copied()
            .find(|v| Some(*v) == requested)
            .unwrap_or(LEGACY_VERSIONS[0]);
        self.legacy = Some(version);
        object([
            ("protocolVersion", version.into()),
            ("capabilities", capabilities()),
            ("serverInfo", server_info()),
            ("instructions", INSTRUCTIONS.into()),
        ])
    }
}

/// Whether a request is served by 2026-07-28: it names the protocol version in its `_meta`.
fn is_modern(params: &Object) -> Result<bool, RpcError> {
    let meta = params.get("_meta").and_then(Value::as_object);
    let Some(version) = meta.and_then(|m| m.get(META_VERSION)) else {
        return Ok(false);
    };
    let Some(version) = version.as_str() else {
        return Err(rpc_error(
            INVALID_PARAMS,
            format!("params._meta[\"{META_VERSION}\"] is a string."),
        ));
    };
    if version != PROTOCOL_VERSION {
        return Err(RpcError(
            UNSUPPORTED_PROTOCOL_VERSION,
            "Unsupported protocol version".to_owned(),
            Some(Value::Object(object([
                ("supported", all_versions()),
                ("requested", version.into()),
            ]))),
        ));
    }
    if meta
        .and_then(|m| m.get(META_CAPABILITIES))
        .and_then(Value::as_object)
        .is_none()
    {
        return Err(rpc_error(
            INVALID_PARAMS,
            format!("Missing params._meta[\"{META_CAPABILITIES}\"] (an object, may be empty)."),
        ));
    }
    Ok(true)
}

fn discover() -> Object {
    object([
        ("supportedVersions", all_versions()),
        ("capabilities", capabilities()),
        ("instructions", INSTRUCTIONS.into()),
        ("ttlMs", TTL_MS.into()),
        ("cacheScope", "public".into()),
    ])
}

// ─── Tools ───────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    DiffGraphs,
    ListChanges,
    WriteReport,
}

const TOOLS: [Tool; 3] = [Tool::DiffGraphs, Tool::ListChanges, Tool::WriteReport];

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::DiffGraphs => "diff_graphs",
            Tool::ListChanges => "list_changes",
            Tool::WriteReport => "write_report",
        }
    }

    fn arguments(self) -> Vec<&'static str> {
        let mut out = vec![
            "before",
            "after",
            "before_text",
            "after_text",
            "format",
            "before_format",
            "after_format",
            "match",
            "threshold",
            "hierarchy",
            "edge_identity",
            "ignore_attrs",
        ];
        out.extend_from_slice(match self {
            Tool::DiffGraphs => &["hunk_limit"],
            Tool::ListChanges => &["offset", "limit", "kind", "phase", "node"],
            Tool::WriteReport => &["output", "title"],
        });
        out
    }
}

/// The JSON Schema (2020-12, the default dialect) of a parsed JSON text: the schemas are
/// written as JSON, which reads better than code that builds them.
fn schema(text: &str) -> Value {
    json::parse(text).unwrap_or_default()
}

const SHARED_PROPERTIES: &str = r#"
    "before": {"type": "string", "minLength": 1, "description": "The graph before the change: a file path, relative to the server's working directory or absolute. Not - (stdin carries the protocol). Pass before or before_text."},
    "after": {"type": "string", "minLength": 1, "description": "The graph after the change: a file path, as before. Pass after or after_text."},
    "before_text": {"type": "string", "description": "The graph before the change as text (what the file would hold), instead of before; it needs format or before_format. Messages and titles call it before_text. Nothing is written to disk. A request is at most 4 MiB: pass larger graphs as files."},
    "after_text": {"type": "string", "description": "The graph after the change as text, instead of after; it needs format or after_format. Messages and titles call it after_text."},
    "format": {"type": "string", "enum": ["auto", "json", "jsonld", "turtle", "ntriples", "nquads", "trig", "rdfxml", "obo", "graphml", "gexf"], "description": "The format of both graphs, as --format; auto (the default) detects it from the file name and content. A side passed as text needs a format other than auto, here or in before_format / after_format."},
    "before_format": {"type": "string", "enum": ["auto", "json", "jsonld", "turtle", "ntriples", "nquads", "trig", "rdfxml", "obo", "graphml", "gexf"], "description": "The format of the before graph, as --before-format; it overrides format."},
    "after_format": {"type": "string", "enum": ["auto", "json", "jsonld", "turtle", "ntriples", "nquads", "trig", "rdfxml", "obo", "graphml", "gexf"], "description": "The format of the after graph, as --after-format; it overrides format."},
    "match": {"type": "string", "enum": ["id", "auto", "similarity"], "description": "Node matching, as --match: id, auto (the default) or similarity. Use similarity when node ids are generated on each run, as in LLM extraction."},
    "threshold": {"type": "number", "minimum": 0, "maximum": 1, "description": "The similarity acceptance threshold, as --threshold (default 0.82)."},
    "hierarchy": {"type": "array", "items": {"type": "string"}, "description": "Hierarchy predicates, as --hierarchy; they replace the defaults when given."},
    "edge_identity": {"type": "string", "enum": ["structure", "id"], "description": "Override the graph files’ edge identity, as --edge-identity."},
    "ignore_attrs": {"type": "array", "items": {"type": "string"}, "description": "Attributes to ignore when comparing, as --ignore-attr."}"#;

fn input_schema(tool: Tool) -> Value {
    let (extra, required) = match tool {
        Tool::DiffGraphs => (
            format!(
                r#","hunk_limit": {{"type": "integer", "minimum": 0, "default": {MARKDOWN_HUNK_LIMIT}, "description": "How many hunks the Markdown lists by phase, at most (0 lists all); it says how many more there are. Default {MARKDOWN_HUNK_LIMIT}, as kgdiff --markdown."}}"#
            ),
            "[]",
        ),
        Tool::ListChanges => (
            format!(
                r#","offset": {{"type": "integer", "minimum": 0, "default": 0, "description": "How many matching hunks to skip: 0 for the first page, then next_offset with the same filters."}},
    "limit": {{"type": "integer", "minimum": 1, "maximum": {PAGE_MAX}, "default": {PAGE_DEFAULT}, "description": "How many hunks to return, at most {PAGE_MAX}. Default {PAGE_DEFAULT}."}},
    "kind": {{"type": "string", "enum": ["add", "remove", "merge", "split", "modify", "relations"], "description": "Only hunks of this kind."}},
    "phase": {{"type": "string", "enum": ["remove", "restructure", "modify", "add"], "description": "Only hunks in this replay phase."}},
    "node": {{"type": "string", "minLength": 1, "description": "Exact union node ID (after ID, otherwise before ID) in the hunk's nodes or context, not a label."}}"#
            ),
            "[]",
        ),
        Tool::WriteReport => (
            r#","output": {"type": "string", "minLength": 1, "description": "The HTML file to write, as -o: relative to the server's working directory or absolute. An existing file is replaced, except the inputs."},
    "title": {"type": "string", "description": "The report's title, as --title; by default it is made from the graphs' names."}"#
                .to_owned(),
            r#"["output"]"#,
        ),
    };
    schema(&format!(
        r#"{{"type": "object", "properties": {{{SHARED_PROPERTIES}{extra}}}, "required": {required}, "additionalProperties": false}}"#
    ))
}

fn output_schema(tool: Tool) -> Value {
    schema(match tool {
        Tool::DiffGraphs => {
            r#"{"type": "object", "properties": {
    "identical": {"type": "boolean", "description": "Whether the graphs are the same."},
    "hunks": {"type": "object", "properties": {"total": {"type": "integer"}, "listed": {"type": "integer"}, "omitted": {"type": "integer"}}, "required": ["total", "listed", "omitted"], "description": "The review units the diff groups the changes into, and how many the Markdown lists."},
    "stats": {"type": "object", "description": "The stats of kgdiff --json: added, removed, modified and unchanged nodes and edges, counts before and after, changes by facet and hunks by kind."},
    "messages": {"type": "array", "items": {"type": "string"}, "description": "Warnings about the inputs, as the command line prints them on stderr."}
}, "required": ["identical", "hunks", "stats", "messages"]}"#
        }
        Tool::ListChanges => {
            r#"{"type": "object", "properties": {
    "total": {"type": "integer", "description": "How many hunks match all the filters, before paging. Without filters, the number of hunks in the diff."},
    "offset": {"type": "integer", "description": "The requested offset among matching hunks."},
    "next_offset": {"type": ["integer", "null"], "description": "The offset of the next page; null after the last one."},
    "hunks": {"type": "array", "items": {"type": "object"}, "description": "The page's hunks, as in the hunks of kgdiff --json (id, kind, phase, anchor, nodes, edges, context, ops, requires, summary, order) in review order. The order field is the index in the full diff. Each has three more fields: title and subtitle (the line the summaries list) and changes (the delta ops that ops points to, as in the delta of kgdiff --json)."},
    "messages": {"type": "array", "items": {"type": "string"}, "description": "Warnings about the inputs, as the command line prints them on stderr."}
}, "required": ["total", "offset", "next_offset", "hunks", "messages"]}"#
        }
        Tool::WriteReport => {
            r#"{"type": "object", "properties": {
    "path": {"type": "string", "description": "The absolute path of the report."},
    "messages": {"type": "array", "items": {"type": "string"}, "description": "What the command line prints on stderr: warnings, and the line that names the file written."}
}, "required": ["path", "messages"]}"#
        }
    })
}

fn tool_definition(tool: Tool) -> Value {
    let (title, description, read_only) = match tool {
        Tool::DiffGraphs => (
            "Diff two graph files",
            "Compare two versions of a knowledge graph file. Returns the Markdown summary of \
             `kgdiff --markdown` (what changed, grouped into hunks: merges, splits, moves, renames, \
             added and removed nodes and edges, watched attributes first) and the counts, with \
             the serialized counts in a second text block. Reads the two graphs and writes nothing.",
            true,
        ),
        Tool::ListChanges => (
            "List the changes between two graphs",
            "Compare two versions of a knowledge graph file, as diff_graphs does, and return its \
             hunks as data, a page at a time: the hunks of `kgdiff --json`, each with its title \
             and the delta ops it is made of. All supplied filters (kind, phase, node) apply \
             together before paging. Use it to read a diff that the Markdown of \
             diff_graphs cuts short: start at offset 0 and pass next_offset until it is null. \
             This session may briefly reuse a cached diff. Keep inputs unchanged between pages. \
             Reads the two graphs and writes nothing.",
            true,
        ),
        Tool::WriteReport => (
            "Write an HTML diff report",
            "Write the self-contained interactive HTML report of two versions of a graph file, \
             as `kgdiff <before> <after> -o <output>`, for a human to open in a browser. Returns \
             the report's absolute path. Replaces an existing file at output, but never one of \
             the inputs.",
            false,
        ),
    };
    let mut annotations = object([
        ("title", title.into()),
        ("readOnlyHint", read_only.into()),
        ("openWorldHint", false.into()),
    ]);
    if !read_only {
        annotations.insert("destructiveHint", true);
        annotations.insert("idempotentHint", true);
    }
    Value::Object(object([
        ("name", tool.name().into()),
        ("title", title.into()),
        ("description", description.into()),
        ("inputSchema", input_schema(tool)),
        ("outputSchema", output_schema(tool)),
        ("annotations", Value::Object(annotations)),
    ]))
}

fn tools_list(modern: bool) -> Object {
    let mut out = object([(
        "tools",
        Value::Array(TOOLS.into_iter().map(tool_definition).collect()),
    )]);
    if modern {
        out.insert("ttlMs", TTL_MS);
        out.insert("cacheScope", "public");
    }
    out
}

fn text_block(text: impl Into<String>) -> Value {
    Value::Object(object([
        ("type", "text".into()),
        ("text", text.into().into()),
    ]))
}

/// `tools/call`: an unknown tool or malformed params are protocol errors; everything that goes
/// wrong running a tool, from its arguments on, is a result with `isError`.
fn call_tool(
    params: &Object,
    io: &mut dyn CliIo,
    cache: &mut DiffCache,
) -> Result<Object, RpcError> {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return Err(rpc_error(
            INVALID_PARAMS,
            "tools/call needs the tool's \"name\".",
        ));
    };
    let tool = match name {
        "diff_graphs" => Tool::DiffGraphs,
        "list_changes" => Tool::ListChanges,
        "write_report" => Tool::WriteReport,
        _ => {
            return Err(rpc_error(
                INVALID_PARAMS,
                format!(
                    "Unknown tool: {name}. The tools are diff_graphs, list_changes and write_report."
                ),
            ));
        }
    };
    let arguments = match params.get("arguments") {
        None => Object::new(),
        Some(Value::Object(arguments)) => arguments.clone(),
        Some(_) => {
            return Err(rpc_error(
                INVALID_PARAMS,
                "The \"arguments\" of tools/call are an object.",
            ));
        }
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| run_tool(tool, &arguments, io, cache)))
        .unwrap_or_else(|payload| {
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".to_owned());
            Err(format!(
                "error: Unexpected error: {message}. This is a bug in kgdiff; please report it: {}",
                bug_report_url(VERSION, io.runtime().as_deref())
            ))
        });
    Ok(match outcome {
        Ok((texts, structured)) => object([
            (
                "content",
                Value::Array(texts.into_iter().map(text_block).collect()),
            ),
            ("structuredContent", Value::Object(structured)),
            ("isError", false.into()),
        ]),
        Err(message) => object([
            ("content", Value::Array(vec![text_block(message)])),
            ("isError", true.into()),
        ]),
    })
}

/// The text blocks and the structured content of a successful call, or the error message.
type ToolOutcome = Result<(Vec<String>, Object), String>;

fn run_tool(
    tool: Tool,
    arguments: &Object,
    io: &mut dyn CliIo,
    cache: &mut DiffCache,
) -> ToolOutcome {
    let call = command_line(tool, arguments)?;
    // The texts, at the absolute path their name resolves to, where the pipeline reads them.
    let cwd = io.cwd();
    let cwd = crate::io::path_str(&cwd).map_err(|error| error.to_string())?;
    let texts: Vec<(String, Vec<u8>)> = call
        .texts
        .iter()
        .map(|(name, text)| (paths::resolve(cwd, name), text.as_bytes().to_vec()))
        .collect();
    for (key, path) in &call.paths {
        let absolute = paths::resolve(cwd, path);
        if let Some((name, _)) = call
            .texts
            .iter()
            .find(|(name, _)| paths::resolve(cwd, name) == absolute)
        {
            return Err(format!(
                "error: \"{key}\" is the file \"{path}\", the name the graph of \"{name}\" goes by in this call.\nhint: Pass that graph as text too, or the other one as a file."
            ));
        }
    }
    let mut capture = Capture {
        inner: io,
        stderr: String::new(),
        texts,
    };
    let outcome = match parse_command_line(&call.argv) {
        Ok(Command::Diff(options)) => match tool {
            Tool::DiffGraphs => cache.render(&options, &mut capture, |diff, title, locale| {
                diff_graphs(diff, title, locale, &options, call.hunk_limit)
            }),
            Tool::ListChanges => cache.render(&options, &mut capture, |diff, _, locale| {
                list_changes(diff, locale, call.page, &call.filter)
            }),
            Tool::WriteReport => write_report(&options, &mut capture),
        },
        Ok(_) => unreachable!("a command line with two positionals is a diff"),
        Err(failure) => Err(failure),
    };
    let messages = capture.messages();
    match outcome {
        Ok((mut texts, mut structured)) => {
            structured.insert(
                "messages",
                Value::Array(messages.iter().map(|m| Value::from(m.as_str())).collect()),
            );
            if let Some(serialized) = texts.last_mut() {
                // The serialized structured content, for clients that do not read it.
                *serialized = json::to_string(&Value::Object(structured.clone()));
            }
            Ok((texts, structured))
        }
        Err(mut failure) => {
            // The other input can have a different kind of path. Use the argument
            // that failed, before formatting the error or resolving the path.
            if let Failure::Cli(error) = &mut failure
                && let Some(path) = &error.missing_input
            {
                error.hint = Some(if paths::is_absolute(path) {
                    "Check the path.".to_owned()
                } else {
                    format!(
                        "Check the path. Relative paths resolve against {}, the server's working directory. Use an absolute path or set the MCP server's working directory (cwd) to the directory containing your graphs.",
                        io.cwd().display()
                    )
                });
            }
            let mut text = format_error(&failure, &Painter::plain(), false, None);
            text = text.replace("--edge-identity (edgeIdentity)", "edge_identity");
            // The report's path is the argument `output` here, not the flag `--html`.
            if tool == Tool::WriteReport {
                text = text.replacen("error: --html \"", "error: output \"", 1);
            }
            // So are the formats of one side.
            if call.side_formats {
                text = text
                    .replace("--before-format", "before_format")
                    .replace("--after-format", "after_format");
            }
            for message in messages {
                text = format!("{message}\n{text}");
            }
            Err(js_trim_end(&text))
        }
    }
}

fn js_trim_end(text: &str) -> String {
    kgdiff_core::js::trim_end(text).to_owned()
}

/// A filter selects whole hunks, never a subset of the changes in one.
#[derive(Default)]
struct HunkFilter {
    kind: Option<HunkKind>,
    phase: Option<ReplayPhase>,
    node: Option<UnionId>,
}

impl HunkFilter {
    fn matches(&self, hunk: &Hunk) -> bool {
        self.kind.is_none_or(|kind| hunk.kind == kind)
            && self.phase.is_none_or(|phase| hunk.phase == phase)
            && self
                .node
                .as_ref()
                .is_none_or(|id| hunk.nodes.contains(id) || hunk.context.contains(id))
    }
}

/// A tool call as a command line, and what the command line does not carry.
#[derive(Default)]
struct Call {
    argv: Vec<String>,
    /// `diff_graphs`: `hunk_limit`.
    hunk_limit: usize,
    /// `list_changes`: offset and limit.
    page: (usize, usize),
    filter: HunkFilter,
    /// The sides passed as text: the name on the command line, and the text.
    texts: Vec<(&'static str, String)>,
    /// The sides passed as paths: the argument, and the path.
    paths: Vec<(&'static str, String)>,
    /// Whether `before_format` or `after_format` is given.
    side_formats: bool,
}

/// The `kgdiff <before> <after>` command line of a tool call: every value inline (`--match=id`)
/// and the paths after `--`, so that no argument can pass for another option. A side passed as
/// text is named after its argument (`before_text`).
fn command_line(tool: Tool, arguments: &Object) -> Result<Call, String> {
    let allowed = tool.arguments();
    if let Some(key) = arguments.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!(
            "error: Unknown argument \"{}\" for {}.\nhint: Expected: {}.",
            key.as_str(),
            tool.name(),
            allowed.join(", ")
        ));
    }
    let string = |key: &str| -> Result<Option<String>, String> {
        match arguments.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str().to_owned())),
            Some(_) => Err(format!("error: \"{key}\" is a string.")),
        }
    };
    let path = |key: &str| -> Result<String, String> {
        match string(key)? {
            None => Err(format!("error: Missing \"{key}\": a file path.")),
            Some(p) if p.is_empty() => Err(format!("error: \"{key}\" is empty: pass a file path.")),
            Some(p) if p == STDIO => Err(format!(
                "error: \"{key}\" cannot be - here: stdin carries the protocol.\nhint: Write the graph to a file and pass its path."
            )),
            Some(p) => Ok(p),
        }
    };
    let list = |key: &str| -> Result<Vec<String>, String> {
        match arguments.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| format!("error: \"{key}\" is a list of strings."))
                })
                .collect(),
            Some(_) => Err(format!("error: \"{key}\" is a list of strings.")),
        }
    };
    let mut call = Call::default();
    // One side: its path, or its text under the name of its argument.
    let mut side = |key: &'static str,
                    text_key: &'static str,
                    format_key: &'static str|
     -> Result<String, String> {
        match (string(key)?, string(text_key)?) {
            (Some(_), Some(_)) => Err(format!(
                "error: Pass \"{key}\" or \"{text_key}\", not both."
            )),
            (None, None) => Err(format!(
                "error: Missing \"{key}\": a file path, or the graph as text in \"{text_key}\"."
            )),
            (Some(_), None) => {
                let p = path(key)?;
                call.paths.push((key, p.clone()));
                Ok(p)
            }
            (None, Some(text)) => {
                let format = match string(format_key)? {
                    Some(format) => Some(format),
                    None => string("format")?,
                };
                if format.is_none_or(|f| f == "auto") {
                    return Err(format!(
                        "error: \"{text_key}\" needs a format: there is no file name to detect it from.\nhint: Pass \"format\" or \"{format_key}\" (json, jsonld, turtle, ntriples, nquads, trig, rdfxml, obo, graphml or gexf)."
                    ));
                }
                call.texts.push((text_key, text));
                Ok(text_key.to_owned())
            }
        }
    };
    let before = side("before", "before_text", "before_format")?;
    let after = side("after", "after_text", "after_format")?;
    let mut argv = vec!["--color=never".to_owned()];
    if let Some(format) = string("format")? {
        argv.push(format!("--format={format}"));
    }
    if let Some(format) = string("before_format")? {
        argv.push(format!("--before-format={format}"));
        call.side_formats = true;
    }
    if let Some(format) = string("after_format")? {
        argv.push(format!("--after-format={format}"));
        call.side_formats = true;
    }
    if let Some(strategy) = string("match")? {
        argv.push(format!("--match={strategy}"));
    }
    match arguments.get("threshold") {
        None | Some(Value::Null) => {}
        Some(Value::Number(n)) => {
            let mut text = String::new();
            json::push_json_number(&mut text, *n);
            argv.push(format!("--threshold={text}"));
        }
        Some(_) => return Err("error: \"threshold\" is a number from 0 to 1.".to_owned()),
    }
    for predicate in list("hierarchy")? {
        argv.push(format!("--hierarchy={predicate}"));
    }
    if let Some(identity) = string("edge_identity")? {
        argv.push(format!("--edge-identity={identity}"));
    }
    for key in list("ignore_attrs")? {
        argv.push(format!("--ignore-attr={key}"));
    }
    // A whole number, 0 or more; `Err(())` for anything else.
    let count = |key: &str| -> Result<Option<usize>, ()> {
        match arguments.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(n)) if *n >= 0.0 && n.fract() == 0.0 && n.is_finite() => {
                Ok(Some(kgdiff_core::util::f64_to_count(*n)))
            }
            Some(_) => Err(()),
        }
    };
    call.hunk_limit = MARKDOWN_HUNK_LIMIT;
    match tool {
        Tool::DiffGraphs => {
            if let Some(limit) = count("hunk_limit").map_err(|()| {
                "error: \"hunk_limit\" is a whole number, 0 or more (0 lists all).".to_owned()
            })? {
                call.hunk_limit = limit;
            }
        }
        Tool::ListChanges => {
            let offset = count("offset").map_err(|()| {
                "error: \"offset\" is a whole number, 0 or more: 0 for the first page, then the next_offset of the page before.".to_owned()
            })?;
            let limit = match count("limit") {
                Ok(None) => PAGE_DEFAULT,
                Ok(Some(limit)) if (1..=PAGE_MAX).contains(&limit) => limit,
                _ => {
                    return Err(format!(
                        "error: \"limit\" is a whole number from 1 to {PAGE_MAX} (default {PAGE_DEFAULT})."
                    ));
                }
            };
            call.page = (offset.unwrap_or(0), limit);
            if let Some(kind) = string("kind")? {
                call.filter.kind = Some(HunkKind::from_name(&kind).ok_or(
                    "error: \"kind\" must be add, remove, merge, split, modify or relations.",
                )?);
            }
            if let Some(phase) = string("phase")? {
                call.filter.phase = Some(
                    ReplayPhase::from_name(&phase)
                        .ok_or("error: \"phase\" must be remove, restructure, modify or add.")?,
                );
            }
            if let Some(node) = string("node")? {
                if node.is_empty() {
                    return Err("error: \"node\" is empty: pass a union node ID.".to_owned());
                }
                call.filter.node = Some(node.into());
            }
        }
        Tool::WriteReport => {
            argv.push(format!("--html={}", path("output")?));
            if let Some(title) = string("title")? {
                argv.push(format!("--title={title}"));
            }
        }
    }
    argv.extend(["--".to_owned(), before, after]);
    call.argv = argv;
    Ok(call)
}

const CACHE_SLOTS: usize = 2;

#[derive(PartialEq, Eq)]
enum SideKey {
    Inline {
        name: String,
        bytes: Vec<u8>,
    },
    File {
        // Warnings use the original spelling, even for two aliases of the same file.
        name: String,
        resolved: String,
        realpath: PathBuf,
        dev: u64,
        ino: u64,
        size: u64,
        modified: SystemTime,
    },
}

impl SideKey {
    fn new(name: &str, io: &mut Capture<'_>) -> Option<Self> {
        let resolved = resolve_path(io, name).ok()?;
        let path = Path::new(&resolved);
        if let Some((_, bytes)) = io.text(path) {
            return Some(Self::Inline {
                name: name.to_owned(),
                bytes: bytes.to_vec(),
            });
        }
        let stat = io.stat(path).ok()??;
        let modified = stat.modified?;
        // A same-size rewrite can share this timestamp. Do not even populate the
        // cache until the whole second has elapsed, or if the clock is behind.
        if io.now().ok()?.duration_since(modified).ok()?.as_secs() == 0 {
            return None;
        }
        Some(Self::File {
            name: name.to_owned(),
            realpath: io.realpath(path).ok()?,
            resolved,
            dev: stat.dev,
            ino: stat.ino,
            size: stat.size,
            modified,
        })
    }
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    before: SideKey,
    after: SideKey,
    before_format: Format,
    after_format: Format,
    languages: Option<Vec<String>>,
    allow_empty: bool,
    diff_options: String,
    title: Option<String>,
    locale: Locale,
    max_input_bytes: u64,
}

impl CacheKey {
    fn new(o: &DiffCommandOptions, locale: Locale, io: &mut Capture<'_>) -> Option<Self> {
        Some(Self {
            max_input_bytes: max_input_bytes(io).ok()?,
            before: SideKey::new(&o.before, io)?,
            after: SideKey::new(&o.after, io)?,
            before_format: o.before_format,
            after_format: o.after_format,
            languages: o.languages.clone(),
            allow_empty: o.allow_empty,
            diff_options: json::to_string(&o.diff),
            title: o.title.clone(),
            locale,
        })
    }
}

struct CachedDiff {
    key: CacheKey,
    result: DiffResult,
    title: String,
    messages: Vec<String>,
}

#[derive(Default)]
struct DiffCache {
    // Oldest first. The stdio loop handles one request at a time.
    entries: Vec<CachedDiff>,
}

impl DiffCache {
    fn render<T>(
        &mut self,
        options: &DiffCommandOptions,
        io: &mut Capture<'_>,
        render: impl FnOnce(&DiffResult, &str, Locale) -> CliResult<T>,
    ) -> CliResult<T> {
        let ctx = OutputContext::new(io, &options.common);
        let key = CacheKey::new(options, ctx.locale, io);
        if let Some(key) = &key
            && let Some(index) = self.entries.iter().position(|entry| entry.key == *key)
        {
            let entry = &self.entries[index];
            io.stderr = entry.messages.join("\n");
            let output = render(&entry.result, &entry.title, ctx.locale)?;
            self.entries[index..].rotate_left(1);
            return Ok(output);
        }
        let run = read_and_diff(options, &ctx, io)?;
        let output = render(&run.result, &run.title, ctx.locale)?;
        if let Some(key) = key {
            let entry = CachedDiff {
                key,
                result: run.result,
                title: run.title,
                messages: io.messages(),
            };
            if self.entries.len() == CACHE_SLOTS {
                self.entries.remove(0);
            }
            self.entries.push(entry);
        }
        Ok(output)
    }
}

fn diff_graphs(
    diff: &DiffResult,
    title: &str,
    locale: Locale,
    options: &DiffCommandOptions,
    hunk_limit: usize,
) -> CliResult<(Vec<String>, Object)> {
    let generator = format!("kgdiff {VERSION}");
    let mut markdown = MarkdownOptions::new(locale, title, &generator);
    markdown.watch = options.watch_attrs.as_deref();
    markdown.hunk_limit = hunk_limit;
    let text = render_markdown(diff, &markdown)?;
    let total = diff.hunks().len();
    let listed = if hunk_limit == 0 {
        total
    } else {
        total.min(hunk_limit)
    };
    let structured = object([
        ("identical", diff.stats.identical.into()),
        (
            "hunks",
            Value::Object(object([
                ("total", total.into()),
                ("listed", listed.into()),
                ("omitted", (total - listed).into()),
            ])),
        ),
        ("stats", diff.stats.to_value()),
    ]);
    // The second block becomes the serialized structured content.
    Ok((vec![text, String::new()], structured))
}

fn list_changes(
    diff: &DiffResult,
    locale: Locale,
    (offset, limit): (usize, usize),
    filter: &HunkFilter,
) -> CliResult<(Vec<String>, Object)> {
    let mut total = 0;
    let mut lines = Vec::new();
    let mut hunks = Vec::new();
    // Count every match, but only format and retain the requested page.
    for hunk in diff.hunks().iter().filter(|h| filter.matches(h)) {
        total += 1;
        if total <= offset || hunks.len() == limit {
            continue;
        }
        let (title, subtitle) = format_hunk(hunk, diff, locale)?;
        lines.push(if subtitle.is_empty() {
            format!("- {title} ({})", hunk.id)
        } else {
            format!("- {title} — {subtitle} ({})", hunk.id)
        });
        let Value::Object(mut item) = hunk.to_value() else {
            unreachable!("a hunk is an object")
        };
        item.insert("title", title);
        item.insert("subtitle", subtitle);
        let changes = hunk
            .ops
            .iter()
            .filter_map(|&i| diff.delta.ops.get(i))
            .map(DeltaOp::to_value)
            .collect();
        item.insert("changes", Value::Array(changes));
        hunks.push(Value::Object(item));
    }
    let start = offset.min(total);
    let end = start + hunks.len();
    let next = (end < total).then_some(end);
    let mut text = if diff.hunks().is_empty() {
        "The graphs are the same: no hunks.".to_owned()
    } else if total == 0 {
        "No hunks match the filters.".to_owned()
    } else if start == end && total < diff.hunks().len() {
        format!("No hunks from offset {offset}: {total} matched the filters.")
    } else if start == end {
        format!("No hunks from offset {offset}: the diff has {total}.")
    } else {
        let heading = if total < diff.hunks().len() {
            "Matching hunks"
        } else {
            "Hunks"
        };
        format!(
            "{heading} {}–{end} of {total}, in review order:\n{}\n",
            start + 1,
            lines.join("\n")
        )
    };
    if let Some(next) = next {
        text.push_str(&format!("Next page: offset {next}."));
    } else if start < end {
        text.push_str("This is the last page.");
    }
    let structured = object([
        ("total", total.into()),
        ("offset", offset.into()),
        ("next_offset", next.map_or(Value::Null, Value::from)),
        ("hunks", Value::Array(hunks)),
    ]);
    // The second block becomes the serialized structured content.
    Ok((vec![text, String::new()], structured))
}

fn write_report(
    options: &crate::args::DiffCommandOptions,
    io: &mut Capture<'_>,
) -> CliResult<(Vec<String>, Object)> {
    run_diff_with_match_hint(options, io, r#"match: "similarity""#)?;
    let output = options.html.as_deref().unwrap_or_default();
    let path = resolve_path(io, output)?;
    let text = format!("Wrote the report to {path}.");
    let structured = object([("path", path.into())]);
    Ok((vec![text, String::new()], structured))
}

// ─── The process a tool sees ─────────────────────────────────────────────────

/// The server's [`CliIo`] for a tool call: files, environment and clock as they are, stdout
/// dropped and stderr captured (stdout belongs to the protocol), no terminal, no stdin, nothing opened.
/// The sides passed as text are files only it has, read at the absolute path of their name.
struct Capture<'a> {
    inner: &'a mut dyn CliIo,
    stderr: String,
    texts: Vec<(String, Vec<u8>)>,
}

impl Capture<'_> {
    /// What the command wrote on stderr, line by line.
    fn messages(&self) -> Vec<String> {
        self.stderr
            .lines()
            .map(kgdiff_core::js::trim_end)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// The index and bytes of the text served at `path`, if one is.
    fn text(&self, path: &Path) -> Option<(usize, &[u8])> {
        self.texts
            .iter()
            .enumerate()
            .find(|(_, (at, _))| Path::new(at) == path)
            .map(|(i, (_, bytes))| (i, bytes.as_slice()))
    }
}

impl Env for Capture<'_> {
    fn var(&self, name: &str) -> Option<String> {
        self.inner.var(name)
    }
}

impl CliIo for Capture<'_> {
    /// The text summary `-o` prints too: the tool's result says what it needs.
    fn write_stdout(&mut self, _text: &str) {}
    fn write_stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }
    fn read_stdin(&mut self, _max_bytes: u64) -> Result<Vec<u8>, StdinError> {
        Err(StdinError::Io(std::io::Error::other(
            "stdin carries the MCP protocol",
        )))
    }
    fn read_file(&mut self, path: &Path) -> std::io::Result<Vec<u8>> {
        if let Some((_, bytes)) = self.text(path) {
            return Ok(bytes.to_vec());
        }
        self.inner.read_file(path)
    }
    fn write_file(&mut self, path: &Path, data: &[u8]) -> std::io::Result<()> {
        self.inner.write_file(path, data)
    }
    /// A text's size is what the input size limit checks; its identity is one no file has, so
    /// that an output of the same name is refused as one of the inputs.
    fn stat(&mut self, path: &Path) -> std::io::Result<Option<FileStat>> {
        if let Some((index, bytes)) = self.text(path) {
            return Ok(Some(FileStat {
                dev: u64::MAX,
                modified: None,
                ino: u64::try_from(index).unwrap_or(u64::MAX),
                size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            }));
        }
        self.inner.stat(path)
    }
    fn realpath(&mut self, path: &Path) -> std::io::Result<PathBuf> {
        if self.text(path).is_some() {
            return Ok(path.to_owned());
        }
        self.inner.realpath(path)
    }
    fn cwd(&self) -> PathBuf {
        self.inner.cwd()
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn stderr_is_tty(&self) -> bool {
        false
    }
    fn stdin_is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<usize> {
        None
    }
    fn runtime(&self) -> Option<String> {
        self.inner.runtime()
    }
    fn now(&mut self) -> std::io::Result<SystemTime> {
        self.inner.now()
    }
    fn make_temp_dir(&mut self) -> std::io::Result<PathBuf> {
        self.inner.make_temp_dir()
    }
    fn open_file(&mut self, _path: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("kgdiff mcp opens nothing"))
    }
    fn viewer_bundle(
        &mut self,
        part: ViewerBundle,
    ) -> Result<std::borrow::Cow<'static, str>, ViewerMissing> {
        self.inner.viewer_bundle(part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_call_becomes_a_command_line_no_argument_can_hijack() {
        let mut arguments = Object::new();
        arguments.insert("before", "--json");
        arguments.insert("after", "b.json");
        arguments.insert("match", "id");
        arguments.insert("threshold", 0.9);
        arguments.insert("ignore_attrs", vec![Value::from("x"), Value::from("y")]);
        let call = command_line(Tool::DiffGraphs, &arguments).unwrap_or_default();
        assert_eq!(
            call.argv,
            [
                "--color=never",
                "--match=id",
                "--threshold=0.9",
                "--ignore-attr=x",
                "--ignore-attr=y",
                "--",
                "--json",
                "b.json"
            ]
        );
        assert_eq!(call.hunk_limit, MARKDOWN_HUNK_LIMIT);
    }

    #[test]
    fn a_side_passed_as_text_goes_by_the_name_of_its_argument() {
        let mut arguments = Object::new();
        arguments.insert("before", "a.ttl");
        arguments.insert("after_text", "<a> <b> <c> .");
        arguments.insert("after_format", "turtle");
        let call = command_line(Tool::ListChanges, &arguments).unwrap_or_default();
        assert_eq!(
            call.argv,
            [
                "--color=never",
                "--after-format=turtle",
                "--",
                "a.ttl",
                "after_text"
            ]
        );
        assert_eq!(call.texts, [("after_text", "<a> <b> <c> .".to_owned())]);
        assert_eq!(call.paths, [("before", "a.ttl".to_owned())]);
        assert_eq!(call.page, (0, PAGE_DEFAULT));
    }

    #[test]
    fn the_schemas_are_json() {
        for tool in TOOLS {
            assert!(input_schema(tool).as_object().is_some());
            assert!(output_schema(tool).as_object().is_some());
            let properties = input_schema(tool)
                .get("properties")
                .and_then(Value::as_object)
                .map(|p| p.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>())
                .unwrap_or_default();
            assert_eq!(properties, tool.arguments());
        }
    }
}
