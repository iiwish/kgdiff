//! `kgdiff mcp`: the protocol (both eras), the tools on the example datasets against the
//! command line's own outputs, tool errors, and a whole session through the real binary.

mod common;

use std::borrow::Cow;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use common::{CWD, dataset, io, repo, run_with};
use kgdiff::io::{CliIo, Env, FileStat, StdinError, ViewerBundle, ViewerMissing};
use kgdiff::testing::MemoryIo;
use kgdiff_core::js::{Object, Value, json};

const MODERN_META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;

/// The answers of a session: `lines` on stdin, one JSON value per line of stdout.
fn session(mut io: MemoryIo, lines: &[String]) -> (Vec<Value>, MemoryIo) {
    let mut input = lines.join("\n");
    input.push('\n');
    io = io.with_stdin(input);
    let code = kgdiff::cli::run(&["mcp".to_owned()], &mut io);
    assert_eq!(code, 0, "stderr: {}", io.stderr);
    let answers = io
        .stdout
        .lines()
        .map(|line| json::parse(line).unwrap_or_else(|_| panic!("not JSON: {line}")))
        .collect();
    (answers, io)
}

/// A legacy session (`initialize` first) of `requests`; their answers, without initialize's.
fn legacy(io: MemoryIo, requests: &[String]) -> (Vec<Value>, MemoryIo) {
    let mut lines = vec![INITIALIZE.to_owned(), INITIALIZED.to_owned()];
    lines.extend(requests.iter().cloned());
    let (mut answers, io) = session(io, &lines);
    answers.remove(0);
    (answers, io)
}

fn quoted(text: &str) -> String {
    json::to_string(&Value::from(text))
}

/// A `tools/call` request with JSON `arguments`.
fn call(id: usize, tool: &str, arguments: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#
    )
}

fn result(answer: &Value) -> &Object {
    answer
        .get("result")
        .and_then(Value::as_object)
        .unwrap_or_else(|| panic!("no result: {}", json::to_string(answer)))
}

fn error_code(answer: &Value) -> f64 {
    answer
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("no error: {}", json::to_string(answer)))
}

fn text(answer: &Value, block: usize) -> String {
    result(answer)
        .get("content")
        .and_then(Value::as_array)
        .and_then(|c| c.get(block))
        .and_then(|b| b.get("text"))
        .and_then(Value::as_str)
        .unwrap()
        .to_owned()
}

fn is_error(answer: &Value) -> bool {
    result(answer).get("isError") == Some(&Value::Bool(true))
}

fn structured(answer: &Value) -> &Value {
    result(answer).get("structuredContent").unwrap()
}

/// The tool arguments of a dataset's options, `None` when it uses a flag the tools do not have.
fn dataset_arguments(id: &str) -> Option<(common::Dataset, String)> {
    let d = dataset(id);
    let mut arguments = Object::new();
    arguments.insert("before", d.before.as_str());
    arguments.insert("after", d.after.as_str());
    let mut hierarchy = Vec::new();
    let mut ignore = Vec::new();
    let mut flags = d.flags.iter();
    while let Some(flag) = flags.next() {
        let value = flags.next().map(String::as_str);
        match (flag.as_str(), value) {
            ("--match", Some(v)) => {
                arguments.insert("match", v);
            }
            ("--threshold", Some(v)) => {
                arguments.insert("threshold", v.parse::<f64>().unwrap());
            }
            ("--hierarchy", Some(v)) => hierarchy.push(Value::from(v)),
            ("--ignore-attr", Some(v)) => ignore.push(Value::from(v)),
            _ => return None,
        }
    }
    if !hierarchy.is_empty() {
        arguments.insert("hierarchy", hierarchy);
    }
    if !ignore.is_empty() {
        arguments.insert("ignore_attrs", ignore);
    }
    Some((d, json::to_string(&Value::Object(arguments))))
}

/// The example datasets, by id.
fn datasets() -> Vec<String> {
    let mut ids: Vec<String> =
        std::fs::read_dir(std::path::Path::new(&repo()).join("examples/datasets"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().join("meta.json").exists())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
    ids.sort();
    ids
}

// ─── The protocol ────────────────────────────────────────────────────────────

#[test]
fn initialize_negotiates_a_legacy_revision() {
    let ask = |version: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"{version}","capabilities":{{}},"clientInfo":{{"name":"t","version":"1"}}}}}}"#
        )
    };
    for (asked, answered) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("2099-01-01", "2025-11-25"),
    ] {
        let (answers, _) = session(io(), &[ask(asked)]);
        let r = result(&answers[0]);
        assert_eq!(
            r.get("protocolVersion").and_then(Value::as_str),
            Some(answered)
        );
        assert_eq!(
            r.get("serverInfo")
                .and_then(|i| i.get("version"))
                .and_then(Value::as_str),
            Some(kgdiff::VERSION)
        );
        assert!(r.get("capabilities").and_then(|c| c.get("tools")).is_some());
        assert!(r.get("instructions").and_then(Value::as_str).is_some());
        assert!(r.get("resultType").is_none());
    }
}

#[test]
fn notifications_and_responses_get_no_answer_and_ping_an_empty_result() {
    let (answers, _) = legacy(
        io(),
        &[
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#
                .to_owned(),
            r#"{"jsonrpc":"2.0","id":99,"result":{}}"#.to_owned(),
            String::new(),
            r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#.to_owned(),
        ],
    );
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].get("id").and_then(Value::as_str), Some("p"));
    assert!(result(&answers[0]).is_empty());
}

#[test]
fn lists_the_three_tools_with_their_schemas() {
    let (answers, _) = legacy(
        io(),
        &[r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#.to_owned()],
    );
    let tools = result(&answers[0])
        .get("tools")
        .and_then(Value::as_array)
        .unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t.get("name").and_then(Value::as_str).unwrap())
        .collect();
    assert_eq!(names, ["diff_graphs", "list_changes", "write_report"]);
    let description = tools[0]
        .get("inputSchema")
        .unwrap()
        .get("properties")
        .unwrap()
        .get("match")
        .unwrap()
        .get("description")
        .and_then(Value::as_str)
        .unwrap();
    assert!(description.contains("Use similarity") && description.contains("LLM extraction"));
    for tool in tools {
        let schema = tool.get("inputSchema").unwrap();
        assert_eq!(schema.get("type").and_then(Value::as_str), Some("object"));
        for property in [
            "before",
            "after",
            "before_text",
            "after_text",
            "before_format",
        ] {
            assert!(
                schema
                    .get("properties")
                    .and_then(|p| p.get(property))
                    .is_some()
            );
        }
        assert!(tool.get("outputSchema").is_some());
        assert_eq!(
            tool.get("annotations").and_then(|a| a.get("openWorldHint")),
            Some(&Value::Bool(false))
        );
    }
    assert_eq!(
        tools[0]
            .get("annotations")
            .and_then(|a| a.get("readOnlyHint")),
        Some(&Value::Bool(true))
    );
}

#[test]
fn serves_2026_07_28_requests_without_a_handshake() {
    let (answers, _) = session(
        io(),
        &[
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{{{MODERN_META}}}}}"#
            ),
            format!(
                r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{{MODERN_META}}}}}"#
            ),
        ],
    );
    let discover = result(&answers[0]);
    assert_eq!(
        discover.get("resultType").and_then(Value::as_str),
        Some("complete")
    );
    assert_eq!(
        discover
            .get("supportedVersions")
            .and_then(Value::as_array)
            .and_then(|v| v.first())
            .and_then(Value::as_str),
        Some("2026-07-28")
    );
    let list = result(&answers[1]);
    for r in [discover, list] {
        assert!(r.get("ttlMs").and_then(Value::as_f64).is_some());
        assert_eq!(r.get("cacheScope").and_then(Value::as_str), Some("public"));
        assert_eq!(
            r.get("_meta")
                .and_then(|m| m.get("io.modelcontextprotocol/serverInfo"))
                .and_then(|i| i.get("name"))
                .and_then(Value::as_str),
            Some("kgdiff")
        );
    }
}

#[test]
fn rejects_a_version_it_does_not_have_and_requests_without_meta() {
    let (answers, _) = session(
        io(),
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01","io.modelcontextprotocol/clientCapabilities":{}}}}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#.to_owned(),
        ],
    );
    assert_eq!(error_code(&answers[0]), -32022.0);
    let data = answers[0].get("error").and_then(|e| e.get("data")).unwrap();
    assert_eq!(
        data.get("requested").and_then(Value::as_str),
        Some("1900-01-01")
    );
    assert!(
        data.get("supported")
            .and_then(Value::as_array)
            .unwrap()
            .contains(&Value::from("2025-11-25"))
    );
    assert_eq!(error_code(&answers[1]), -32602.0);
    assert_eq!(error_code(&answers[2]), -32602.0);
}

#[test]
fn answers_malformed_messages_with_json_rpc_errors() {
    let (answers, io) = legacy(
        io(),
        &[
            "not json".to_owned(),
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#.to_owned(),
            r#"{"jsonrpc":"1.0","id":2,"method":"ping"}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"apply_delta"}}"#
                .to_owned(),
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"arguments":{}}}"#
                .to_owned(),
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/list","params":[]}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#.to_owned(),
        ],
    );
    let codes: Vec<f64> = answers[..8].iter().map(error_code).collect();
    assert_eq!(
        codes,
        [
            -32700.0, -32600.0, -32600.0, -32600.0, -32601.0, -32602.0, -32602.0, -32602.0
        ]
    );
    // No id to answer with, except where the message has a valid one.
    let ids: Vec<Option<&Value>> = answers[..4].iter().map(|a| a.get("id")).collect();
    assert_eq!(
        ids,
        [
            Some(&Value::Null),
            Some(&Value::Null),
            Some(&Value::from(2.0)),
            Some(&Value::Null)
        ]
    );
    assert!(
        answers[5]
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap()
            .contains("Unknown tool: apply_delta")
    );
    // The server goes on after each.
    assert_eq!(answers[8].get("id").and_then(Value::as_f64), Some(7.0));
    // Nothing but the banner on stderr.
    assert_eq!(io.stderr.lines().count(), 1);
}

#[test]
fn a_message_beyond_the_limit_is_an_error_and_the_next_one_is_read() {
    let huge = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{"x":"{}"}}}}"#,
        "a".repeat(5 * 1024 * 1024)
    );
    let (answers, _) = legacy(
        io(),
        &[
            huge,
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#.to_owned(),
        ],
    );
    assert_eq!(error_code(&answers[0]), -32600.0);
    assert_eq!(answers[1].get("id").and_then(Value::as_f64), Some(2.0));
}

// ─── diff_graphs ─────────────────────────────────────────────────────────────

#[test]
fn diff_graphs_gives_the_markdown_and_the_stats_of_the_command_line() {
    let mut compared = 0;
    for id in datasets() {
        let Some((d, arguments)) = dataset_arguments(&id) else {
            continue;
        };
        let (answers, _) = legacy(io(), &[call(1, "diff_graphs", &arguments)]);
        let answer = &answers[0];
        assert!(!is_error(answer), "{id}: {}", text(answer, 0));

        let markdown = run_with(&d.argv(&["--markdown"]), io());
        assert_eq!(markdown.code, 0);
        assert_eq!(text(answer, 0), markdown.stdout, "{id}");

        let diff = run_with(&d.argv(&["--json"]), io());
        let expected = json::parse(&diff.stdout).unwrap();
        let s = structured(answer);
        assert_eq!(
            json::to_string(s.get("stats").unwrap()),
            json::to_string(expected.get("stats").unwrap()),
            "{id}"
        );
        let hunks = expected
            .get("hunks")
            .and_then(Value::as_array)
            .unwrap()
            .len();
        assert_eq!(
            s.get("hunks")
                .and_then(|h| h.get("total"))
                .and_then(Value::as_f64),
            Some(hunks as f64)
        );
        // The second block is the structured content, serialized.
        assert_eq!(text(answer, 1), json::to_string(s));
        compared += 1;
    }
    assert!(compared >= 4, "compared {compared} datasets");
}

#[test]
fn diff_graphs_lists_at_most_hunk_limit_hunks_and_says_how_many_it_left_out() {
    let (d, _) = dataset_arguments("enterprise-kg").unwrap();
    let args = |limit: &str| {
        format!(
            r#"{{"before":{},"after":{},"hunk_limit":{limit}}}"#,
            quoted(&d.before),
            quoted(&d.after)
        )
    };
    let (answers, _) = legacy(
        io(),
        &[
            call(1, "diff_graphs", &args("2")),
            call(2, "diff_graphs", &args("0")),
        ],
    );
    let hunks = |answer: &Value, key: &str| {
        structured(answer)
            .get("hunks")
            .and_then(|h| h.get(key))
            .and_then(Value::as_f64)
            .unwrap()
    };
    let total = hunks(&answers[0], "total");
    assert!(total > 2.0);
    assert_eq!(hunks(&answers[0], "listed"), 2.0);
    assert_eq!(hunks(&answers[0], "omitted"), total - 2.0);
    assert!(
        text(&answers[0], 0).contains(&format!("{} more", total - 2.0)),
        "{}",
        text(&answers[0], 0)
    );
    assert_eq!(hunks(&answers[1], "omitted"), 0.0);
    assert!(!text(&answers[1], 0).contains("Open the HTML report for the full list"));
}

#[test]
fn diff_graphs_reads_relative_paths_from_the_working_directory_and_the_cli_options() {
    let before = r#"{"nodes":[{"id":"ada","label":"Ada","note":"x"}],"edges":[]}"#;
    let after = r#"{"nodes":[{"id":"ada","label":"Ada","note":"y"}],"edges":[]}"#;
    let files = || io().file("a.json", before).file("b.json", after);
    let (answers, _) = legacy(
        files(),
        &[
            call(1, "diff_graphs", r#"{"before":"a.json","after":"b.json"}"#),
            call(
                2,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","ignore_attrs":["note"],"match":"id","threshold":0.5}"#,
            ),
        ],
    );
    assert_eq!(
        structured(&answers[0]).get("identical"),
        Some(&Value::Bool(false))
    );
    assert_eq!(
        structured(&answers[1]).get("identical"),
        Some(&Value::Bool(true))
    );
}

#[test]
fn tool_failures_are_results_with_is_error() {
    let ok = r#"{"nodes":[],"edges":[]}"#;
    let mut base = io().file("a.json", ok).file("b.json", ok);
    base = base.file("big.json", "x".repeat(100));
    let (answers, _) = legacy(
        base,
        &[
            call(
                1,
                "diff_graphs",
                r#"{"before":"missing.json","after":"b.json"}"#,
            ),
            call(2, "diff_graphs", r#"{"before":"-","after":"b.json"}"#),
            call(3, "diff_graphs", r#"{"before":"a.json"}"#),
            call(
                4,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","bogus":1}"#,
            ),
            call(
                5,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","match":"sim"}"#,
            ),
            call(
                6,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","threshold":2}"#,
            ),
            call(
                7,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","hunk_limit":-1}"#,
            ),
            call(
                8,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","hierarchy":"is_a"}"#,
            ),
            call(9, "write_report", r#"{"before":"a.json","after":"b.json"}"#),
        ],
    );
    let expect = [
        "Relative paths resolve against /work",
        "stdin carries the protocol",
        "Missing \"after\"",
        "Unknown argument \"bogus\"",
        "Did you mean \"similarity\"?",
        "--threshold",
        "\"hunk_limit\" is a whole number",
        "\"hierarchy\" is a list of strings",
        "Missing \"output\"",
    ];
    let missing = text(&answers[0], 0);
    assert!(missing.contains("Use an absolute path"));
    assert!(missing.contains("MCP server's working directory (cwd)"));
    assert!(!missing.contains("stdin"));
    for (answer, needle) in answers.iter().zip(expect) {
        assert!(is_error(answer), "{}", json::to_string(answer));
        assert!(
            text(answer, 0).contains(needle),
            "{needle} not in {}",
            text(answer, 0)
        );
        assert!(result(answer).get("structuredContent").is_none());
    }
}

#[test]
fn inputs_keep_the_size_limit() {
    let ok = r#"{"nodes":[],"edges":[]}"#;
    let (answers, _) = legacy(
        io().file("a.json", ok)
            .file("b.json", "x".repeat(4096))
            .var("KGDIFF_MAX_INPUT", "1K"),
        &[call(
            1,
            "diff_graphs",
            r#"{"before":"a.json","after":"b.json"}"#,
        )],
    );
    assert!(is_error(&answers[0]));
    assert!(
        text(&answers[0], 0).contains("KGDIFF_MAX_INPUT"),
        "{}",
        text(&answers[0], 0)
    );
}

// ─── write_report ────────────────────────────────────────────────────────────

#[test]
fn write_report_writes_the_report_of_o_and_returns_its_path() {
    let (d, _) = dataset_arguments("enterprise-kg").unwrap();
    let arguments = format!(
        r#"{{"before":{},"after":{},"output":"out/report.html","title":"Review"}}"#,
        quoted(&d.before),
        quoted(&d.after)
    );
    let (answers, io_after) = legacy(
        io().file("out/.keep", ""),
        &[call(1, "write_report", &arguments)],
    );
    let answer = &answers[0];
    assert!(!is_error(answer), "{}", text(answer, 0));
    let path = format!("{CWD}/out/report.html");
    // On Windows the path comes back with its separators (`\work\out\report.html`).
    let slashes = |s: &str| s.replace('\\', "/");
    assert_eq!(
        structured(answer)
            .get("path")
            .and_then(Value::as_str)
            .map(slashes),
        Some(path.clone())
    );
    assert!(slashes(&text(answer, 0)).contains(&path));

    let cli = run_with(
        &[
            d.before.as_str(),
            d.after.as_str(),
            "-o",
            "out/report.html",
            "--title",
            "Review",
        ],
        io().file("out/.keep", ""),
    );
    assert_eq!(cli.code, 0, "{}", cli.stderr);
    assert_eq!(io_after.written_text(&path), cli.file(&path));
}

#[test]
fn write_report_suggests_the_mcp_match_argument() {
    let d = dataset("llm-extraction");
    let arguments = format!(
        r#"{{"before":{},"after":{},"output":"report.html"}}"#,
        quoted(&d.before),
        quoted(&d.after)
    );
    let (answers, _) = legacy(io(), &[call(1, "write_report", &arguments)]);
    let answer = &answers[0];
    assert!(!is_error(answer), "{}", text(answer, 0));
    let messages = structured(answer)
        .get("messages")
        .and_then(Value::as_array)
        .unwrap();
    let mut lines = messages.iter().filter_map(Value::as_str);
    assert!(
        lines
            .clone()
            .any(|line| line.contains(r#"match: "similarity""#))
    );
    assert!(!lines.any(|line| line.contains("--match similarity")));
    assert_eq!(text(answer, 1), json::to_string(structured(answer)));
}

#[test]
fn write_report_keeps_the_overwrite_check() {
    let ok = r#"{"nodes":[],"edges":[]}"#;
    let (answers, io_after) = legacy(
        io().file("a.json", ok).file("b.json", ok),
        &[call(
            1,
            "write_report",
            r#"{"before":"a.json","after":"b.json","output":"a.json"}"#,
        )],
    );
    assert!(is_error(&answers[0]), "{}", text(&answers[0], 0));
    // The message names the tool's argument, not the command line's flag.
    assert!(
        text(&answers[0], 0)
            .starts_with("error: output \"a.json\" is the input <before> \"a.json\""),
        "{}",
        text(&answers[0], 0)
    );
    assert!(io_after.written.is_empty());
}

// ─── Graphs passed as text ───────────────────────────────────────────────────

const BEFORE: &str =
    r#"{"nodes":[{"id":"ada","label":"Ada","note":"x"},{"id":"bob","label":"Bob"}],"edges":[]}"#;
const AFTER: &str = r#"{"nodes":[{"id":"ada","label":"Ada","note":"y"}],"edges":[]}"#;

#[test]
fn a_side_passed_as_text_diffs_as_its_file_and_writes_nothing() {
    let files = || io().file("a.json", BEFORE).file("b.json", AFTER);
    let (answers, io_after) = legacy(
        files(),
        &[
            call(1, "diff_graphs", r#"{"before":"a.json","after":"b.json"}"#),
            call(
                2,
                "diff_graphs",
                &format!(
                    r#"{{"before":"a.json","after_text":{},"format":"json"}}"#,
                    quoted(AFTER)
                ),
            ),
            call(
                3,
                "diff_graphs",
                &format!(
                    r#"{{"before_text":{},"before_format":"json","after":"b.json"}}"#,
                    quoted(BEFORE)
                ),
            ),
            call(
                4,
                "list_changes",
                &format!(
                    r#"{{"before_text":{},"after_text":{},"format":"json"}}"#,
                    quoted(BEFORE),
                    quoted(AFTER)
                ),
            ),
            call(5, "list_changes", r#"{"before":"a.json","after":"b.json"}"#),
        ],
    );
    for answer in &answers {
        assert!(!is_error(answer), "{}", text(answer, 0));
    }
    let stats = |answer: &Value| json::to_string(structured(answer).get("stats").unwrap());
    assert_eq!(stats(&answers[1]), stats(&answers[0]));
    assert_eq!(stats(&answers[2]), stats(&answers[0]));
    // The Markdown names a side passed as text after its argument (`_` escaped).
    let title = |answer: &Value| text(answer, 0).lines().next().unwrap().to_owned();
    assert!(
        title(&answers[0]).contains("a.json → b.json"),
        "{}",
        title(&answers[0])
    );
    assert!(
        title(&answers[1]).contains(r"a.json → after\_text"),
        "{}",
        title(&answers[1])
    );
    assert!(
        title(&answers[2]).contains(r"before\_text → b.json"),
        "{}",
        title(&answers[2])
    );
    assert_eq!(
        json::to_string(structured(&answers[3]).get("hunks").unwrap()),
        json::to_string(structured(&answers[4]).get("hunks").unwrap())
    );
    assert!(io_after.written.is_empty());
}

#[test]
fn write_report_takes_a_side_as_text_and_writes_only_the_report() {
    let (answers, io_after) = legacy(
        io().file("a.json", BEFORE),
        &[
            call(
                1,
                "write_report",
                &format!(
                    r#"{{"before":"a.json","after_text":{},"format":"json","output":"r.html"}}"#,
                    quoted(AFTER)
                ),
            ),
            call(
                2,
                "write_report",
                &format!(
                    r#"{{"before":"a.json","after_text":{},"format":"json","output":"after_text"}}"#,
                    quoted(AFTER)
                ),
            ),
        ],
    );
    assert!(!is_error(&answers[0]), "{}", text(&answers[0], 0));
    let written: Vec<String> = io_after
        .written
        .iter()
        .map(|(p, _)| p.replace('\\', "/"))
        .collect();
    assert_eq!(written, [format!("{CWD}/r.html")]);
    // An output by the name of a text is refused as one of the inputs.
    assert!(is_error(&answers[1]));
    assert!(
        text(&answers[1], 0)
            .starts_with("error: output \"after_text\" is the input <after> \"after_text\""),
        "{}",
        text(&answers[1], 0)
    );
}

#[test]
fn a_side_takes_a_path_or_a_text_and_a_text_takes_a_format() {
    let base = io()
        .file("a.json", BEFORE)
        .file("before_text", BEFORE)
        .file("big.json", "x".repeat(100));
    let after = quoted(AFTER);
    let (answers, io_after) = legacy(
        base.var("KGDIFF_MAX_INPUT", "1K"),
        &[
            call(
                1,
                "diff_graphs",
                &format!(r#"{{"before":"a.json","before_text":{after},"after":"a.json"}}"#),
            ),
            call(2, "diff_graphs", r#"{"after":"a.json"}"#),
            call(
                3,
                "diff_graphs",
                &format!(r#"{{"before":"a.json","after_text":{after}}}"#),
            ),
            call(
                4,
                "diff_graphs",
                &format!(r#"{{"before":"a.json","after_text":{after},"format":"auto"}}"#),
            ),
            call(
                5,
                "diff_graphs",
                &format!(
                    r#"{{"before":"a.json","after_text":{after},"format":"json","after_format":"auto"}}"#
                ),
            ),
            call(
                6,
                "diff_graphs",
                &format!(r#"{{"before":"a.json","after_text":{after},"after_format":"jsn"}}"#),
            ),
            call(
                7,
                "diff_graphs",
                r#"{"before":"a.json","after_text":"","format":"json"}"#,
            ),
            call(
                8,
                "diff_graphs",
                r#"{"before":"a.json","after_text":{"nodes":[]},"format":"json"}"#,
            ),
            call(
                9,
                "diff_graphs",
                &format!(r#"{{"before_text":{after},"after":"before_text","format":"json"}}"#),
            ),
            call(
                10,
                "diff_graphs",
                &format!(
                    r#"{{"before":"a.json","after_text":{},"format":"json"}}"#,
                    quoted(&" ".repeat(2048))
                ),
            ),
            call(
                11,
                "list_changes",
                r#"{"before":"a.json","after_text":"{\"nodes\":[","format":"json"}"#,
            ),
        ],
    );
    let expect = [
        "Pass \"before\" or \"before_text\", not both.",
        "Missing \"before\": a file path, or the graph as text in \"before_text\".",
        "\"after_text\" needs a format",
        "\"after_text\" needs a format",
        "\"after_text\" needs a format",
        "for after_format",
        "<after> \"after_text\" is empty.",
        "\"after_text\" is a string.",
        "\"after\" is the file \"before_text\"",
        "KGDIFF_MAX_INPUT",
        "\"after_text\"",
    ];
    assert_eq!(answers.len(), expect.len());
    for (answer, needle) in answers.iter().zip(expect) {
        assert!(is_error(answer), "{}", json::to_string(answer));
        assert!(
            text(answer, 0).contains(needle),
            "{needle} not in {}",
            text(answer, 0)
        );
        assert!(result(answer).get("structuredContent").is_none());
    }
    assert!(io_after.written.is_empty());
}

// ─── list_changes ────────────────────────────────────────────────────────────

/// A `list_changes` hunk without the fields `--json`'s hunks do not have.
fn json_hunk(hunk: &Value) -> String {
    let mut hunk = hunk.as_object().unwrap().clone();
    for key in ["title", "subtitle", "changes"] {
        hunk.remove(key);
    }
    json::to_string(&Value::Object(hunk))
}

#[test]
fn list_changes_pages_through_the_hunks_of_json() {
    let (d, _) = dataset_arguments("enterprise-kg").unwrap();
    let diff = run_with(&d.argv(&["--json"]), io());
    assert_eq!(diff.code, 0);
    let expected = json::parse(&diff.stdout).unwrap();
    let hunks = expected.get("hunks").and_then(Value::as_array).unwrap();
    let ops = expected
        .get("delta")
        .and_then(|d| d.get("ops"))
        .and_then(Value::as_array)
        .unwrap();
    assert!(hunks.len() > 3, "{} hunks", hunks.len());

    let page = |id: usize, offset: usize| {
        call(
            id,
            "list_changes",
            &format!(
                r#"{{"before":{},"after":{},"offset":{offset},"limit":3}}"#,
                quoted(&d.before),
                quoted(&d.after)
            ),
        )
    };
    let mut listed: Vec<Value> = Vec::new();
    let mut offset = 0;
    let mut pages = 0;
    loop {
        let (answers, _) = legacy(io(), &[page(1, offset)]);
        let answer = &answers[0];
        assert!(!is_error(answer), "{}", text(answer, 0));
        let s = structured(answer);
        assert_eq!(text(answer, 1), json::to_string(s));
        assert_eq!(
            s.get("total").and_then(Value::as_f64),
            Some(hunks.len() as f64)
        );
        assert_eq!(s.get("offset").and_then(Value::as_f64), Some(offset as f64));
        let items = s.get("hunks").and_then(Value::as_array).unwrap();
        assert!(!items.is_empty() && items.len() <= 3);
        for item in items {
            assert!(text(answer, 0).contains(item.get("title").and_then(Value::as_str).unwrap()));
        }
        listed.extend(items.iter().cloned());
        pages += 1;
        match s.get("next_offset") {
            Some(Value::Null) => {
                assert!(text(answer, 0).ends_with("This is the last page."));
                break;
            }
            Some(next) => {
                offset = kgdiff_core::util::f64_to_count(next.as_f64().unwrap());
                assert_eq!(offset, listed.len());
                assert!(text(answer, 0).ends_with(&format!("Next page: offset {offset}.")));
            }
            None => panic!("no next_offset"),
        }
    }
    assert!(pages >= 2);
    // The pages together are the hunks of --json, each with the ops it points to.
    let got: Vec<String> = listed.iter().map(json_hunk).collect();
    let want: Vec<String> = hunks.iter().map(json::to_string).collect();
    assert_eq!(got, want);
    for item in &listed {
        let changes: Vec<String> = item
            .get("changes")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(json::to_string)
            .collect();
        let pointed: Vec<String> = item
            .get("ops")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|i| json::to_string(&ops[kgdiff_core::util::f64_to_count(i.as_f64().unwrap())]))
            .collect();
        assert_eq!(changes, pointed);
    }

    // Past the end: no hunks and no next page.
    let (answers, _) = legacy(io(), &[page(1, hunks.len() + 5)]);
    let s = structured(&answers[0]);
    assert_eq!(
        s.get("hunks").and_then(Value::as_array).map(<[Value]>::len),
        Some(0)
    );
    assert_eq!(s.get("next_offset"), Some(&Value::Null));
}

#[test]
fn list_changes_filters_before_paging_and_keeps_the_original_hunks() {
    let d = dataset("enterprise-kg");
    let request = |id, extra: &str| {
        call(
            id,
            "list_changes",
            &format!(
                r#"{{"before":{},"after":{}{extra}}}"#,
                quoted(&d.before),
                quoted(&d.after)
            ),
        )
    };
    let (answers, _) = legacy(
        io(),
        &[
            request(1, ""),
            request(2, r#","phase":"restructure","limit":2"#),
            request(3, r#","phase":"restructure","limit":2,"offset":2"#),
            request(4, r#","kind":"modify","phase":"restructure""#),
            request(
                5,
                r#","kind":"relations","phase":"restructure","node":"ENTERPRISE""#,
            ),
            request(6, r#","node":"LEGAL_PERSON_REP""#),
            request(7, r#","kind":"modify","phase":"restructure","offset":1"#),
            request(8, r#","kind":"add","phase":"remove""#),
            request(9, r#","node":"ENTER""#),
        ],
    );
    for answer in &answers {
        assert!(!is_error(answer), "{}", text(answer, 0));
        assert_eq!(text(answer, 1), json::to_string(structured(answer)));
    }
    let items = |i: usize| {
        structured(&answers[i])
            .get("hunks")
            .and_then(Value::as_array)
            .unwrap()
    };
    let all = items(0);
    let expected: Vec<_> = all
        .iter()
        .filter(|h| h.get("phase").and_then(Value::as_str) == Some("restructure"))
        .cloned()
        .collect();
    assert_eq!(expected.len(), 4);
    assert_eq!(items(1), &expected[..2]);
    assert_eq!(items(2), &expected[2..]);
    assert!(text(&answers[1], 0).starts_with("Matching hunks 1–2 of 4"));
    for answer in &answers[1..=2] {
        assert_eq!(structured(answer).get("total"), Some(&Value::from(4)));
    }
    assert_eq!(
        structured(&answers[1]).get("next_offset"),
        Some(&Value::from(2))
    );
    assert_eq!(
        structured(&answers[2]).get("next_offset"),
        Some(&Value::Null)
    );
    // A kind and a phase are different: a modified node may have moved.
    // A node may be context for a relation, or a non-anchor member of a merge.
    for (i, id) in [
        (3, "modify:EQUITY_PLEDGE"),
        (4, "relations:TOP10_HOLDERS"),
        (5, "merge:LEGAL_REP"),
    ] {
        let hunk = all
            .iter()
            .find(|h| h.get("id").and_then(Value::as_str) == Some(id))
            .unwrap();
        assert_eq!(items(i), std::slice::from_ref(hunk));
    }
    assert!(items(6).is_empty());
    assert_eq!(structured(&answers[6]).get("total"), Some(&Value::from(1)));
    assert_eq!(
        structured(&answers[6]).get("next_offset"),
        Some(&Value::Null)
    );
    for answer in &answers[7..] {
        assert_eq!(structured(answer).get("total"), Some(&Value::from(0)));
        assert_eq!(structured(answer).get("next_offset"), Some(&Value::Null));
        assert!(text(answer, 0).contains("No hunks match"));
    }
}

#[test]
fn list_changes_matches_exact_node_ids_in_inline_graphs_without_a_handshake() {
    let before = quoted(r#"{"nodes":[{"id":"urn:\u7532:1","label":"old"}]}"#);
    let after = quoted(r#"{"nodes":[{"id":"urn:\u7532:1","label":"new"}]}"#);
    let request = |id, node: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{{MODERN_META},"name":"list_changes","arguments":{{"before_text":{before},"after_text":{after},"format":"json","node":{node}}}}}}}"#
        )
    };
    let (answers, _) = session(
        io(),
        &[request(1, r#""urn:\u7532:1""#), request(2, r#""new""#)],
    );
    assert_eq!(structured(&answers[0]).get("total"), Some(&Value::from(1)));
    assert_eq!(structured(&answers[1]).get("total"), Some(&Value::from(0)));
}

#[test]
fn list_changes_rejects_invalid_filters_and_other_tools_do_not_accept_them() {
    for (tool, filter, expected) in [
        ("list_changes", r#""kind":"rename""#, "\"kind\" must be"),
        ("list_changes", r#""phase":"merge""#, "\"phase\" must be"),
        ("list_changes", r#""node":"""#, "\"node\" is empty"),
        ("list_changes", r#""node":17"#, "\"node\" is a string"),
        (
            "list_changes",
            r#""phase":["add"]"#,
            "\"phase\" is a string",
        ),
        ("diff_graphs", r#""kind":"merge""#, "Unknown argument"),
        ("write_report", r#""node":"a""#, "Unknown argument"),
    ] {
        let args = format!(r#"{{"before":"a.json","after":"b.json",{filter}}}"#);
        let (answers, io) = legacy(io(), &[call(1, tool, &args)]);
        assert!(is_error(&answers[0]), "{args}");
        assert!(
            text(&answers[0], 0).contains(expected),
            "{}",
            text(&answers[0], 0)
        );
        assert!(io.written.is_empty());
    }
}

#[test]
fn list_changes_has_a_default_page_and_checks_its_paging_arguments() {
    let files = || io().file("a.json", BEFORE).file("b.json", BEFORE);
    let (answers, _) = legacy(
        files(),
        &[
            call(1, "list_changes", r#"{"before":"a.json","after":"b.json"}"#),
            call(
                2,
                "list_changes",
                r#"{"before":"a.json","after":"b.json","limit":0}"#,
            ),
            call(
                3,
                "list_changes",
                r#"{"before":"a.json","after":"b.json","limit":201}"#,
            ),
            call(
                4,
                "list_changes",
                r#"{"before":"a.json","after":"b.json","offset":-1}"#,
            ),
            call(
                5,
                "list_changes",
                r#"{"before":"a.json","after":"b.json","offset":"2"}"#,
            ),
            call(
                6,
                "list_changes",
                r#"{"before":"a.json","after":"b.json","hunk_limit":2}"#,
            ),
        ],
    );
    assert!(!is_error(&answers[0]));
    assert_eq!(text(&answers[0], 0), "The graphs are the same: no hunks.");
    let s = structured(&answers[0]);
    assert_eq!(s.get("total").and_then(Value::as_f64), Some(0.0));
    assert_eq!(s.get("next_offset"), Some(&Value::Null));
    let expect = [
        "\"limit\" is a whole number from 1 to 200",
        "\"limit\" is a whole number from 1 to 200",
        "\"offset\" is a whole number",
        "\"offset\" is a whole number",
        "Unknown argument \"hunk_limit\" for list_changes",
    ];
    for (answer, needle) in answers[1..].iter().zip(expect) {
        assert!(is_error(answer), "{}", json::to_string(answer));
        assert!(
            text(answer, 0).contains(needle),
            "{needle} not in {}",
            text(answer, 0)
        );
    }
}

// ─── The real process ────────────────────────────────────────────────────────

#[test]
fn the_binary_speaks_json_on_stdout_only_and_exits_when_stdin_closes() {
    let (d, arguments) = dataset_arguments("enterprise-kg").unwrap();
    let report = std::env::temp_dir().join(format!("kgdiff-mcp-test-{}.html", std::process::id()));
    let report_args = format!(
        r#"{{"before":{},"after":{},"output":{}}}"#,
        quoted(&d.before),
        quoted(&d.after),
        quoted(&report.to_string_lossy())
    );
    let lines = [
        INITIALIZE.to_owned(),
        INITIALIZED.to_owned(),
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#.to_owned(),
        call(2, "diff_graphs", &arguments),
        call(3, "write_report", &report_args),
        "{oops".to_owned(),
        format!(r#"{{"jsonrpc":"2.0","id":4,"method":"tools/list","params":{{{MODERN_META}}}}}"#),
    ];
    let mut child = Command::new(env!("CARGO_BIN_EXE_kgdiff"))
        .arg("mcp")
        .current_dir(repo())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for line in &lines {
            stdin.write_all(line.as_bytes()).unwrap();
            stdin.write_all(b"\n").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    let _ = std::fs::remove_file(&report);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let answers: Vec<Value> = stdout
        .lines()
        .map(|line| json::parse(line).unwrap_or_else(|_| panic!("not JSON: {line}")))
        .collect();
    // initialize, tools/list, diff_graphs, write_report, the parse error, tools/list.
    assert_eq!(answers.len(), 6, "{stdout}");
    assert!(!is_error(&answers[2]), "{}", text(&answers[2], 0));
    assert!(text(&answers[2], 0).starts_with("## kgdiff · "));
    // write_report works where the viewer is compiled in, and says what to do where not.
    let report_text = text(&answers[3], 0);
    assert!(
        !is_error(&answers[3]) || report_text.contains("viewer"),
        "{report_text}"
    );
    assert_eq!(error_code(&answers[4]), -32700.0);
    assert_eq!(
        result(&answers[5])
            .get("resultType")
            .and_then(Value::as_str),
        Some("complete")
    );
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("kgdiff "), "{stderr}");
}

#[test]
fn takes_no_arguments_and_has_a_help_page() {
    let extra = run_with(&["mcp", "a.json"], io());
    assert_eq!(extra.code, 2);
    assert!(extra.stderr.contains("takes no arguments"));
    for argv in [&["mcp", "--help"][..], &["help", "mcp"][..]] {
        let help = run_with(argv, io());
        assert_eq!(help.code, 0);
        assert!(help.stdout.contains("Experimental"), "{}", help.stdout);
        assert!(help.stdout.contains("diff_graphs"));
    }
    // A file named mcp is still a path away.
    let ok = r#"{"nodes":[],"edges":[]}"#;
    let file = run_with(
        &["./mcp", "b.json", "--name-status"],
        io().file("mcp", ok).file("b.json", ok),
    );
    assert_eq!(file.code, 0, "{}", file.stderr);
}

#[test]
fn graph_identity_conflicts_have_a_tool_override() {
    let graph =
        r#"{"format":"kgdiff.graph","version":1,"edgeIdentity":"id","nodes":[],"edges":[]}"#;
    let (answers, _) = legacy(
        io().file("a.json", graph)
            .file("b.json", graph.replace("\"id\"", "\"structure\"")),
        &[
            call(1, "diff_graphs", r#"{"before":"a.json","after":"b.json"}"#),
            call(
                2,
                "diff_graphs",
                r#"{"before":"a.json","after":"b.json","edge_identity":"id"}"#,
            ),
        ],
    );
    assert!(is_error(&answers[0]));
    assert!(text(&answers[0], 0).contains("edge_identity"));
    assert!(!is_error(&answers[1]));
}

#[test]
fn missing_file_hints_use_the_failing_argument_before_path_resolution() {
    let graph = r#"{"nodes":[],"edges":[]}"#;
    let files = io().file("existing.json", graph);
    let input = |id, before: &str, after: &str| {
        call(
            id,
            "diff_graphs",
            &format!(
                r#"{{"before":{},"after":{}}}"#,
                quoted(before),
                quoted(after)
            ),
        )
    };
    let (answers, _) = legacy(
        files,
        &[
            input(1, "existing.json", "/missing.json"),
            input(2, "/missing.json", "missing-relative.json"),
            input(3, "/work/existing.json", "missing-relative.json"),
            input(4, "existing.json", r"C:\data\missing.json"),
            input(5, r"\\server\share\missing.json", "existing.json"),
            input(6, "existing.json", r"C:missing.json"),
        ],
    );
    for (answer, absolute) in
        answers
            .iter()
            .zip([true, true, false, cfg!(windows), cfg!(windows), false])
    {
        assert!(is_error(answer));
        let message = text(answer, 0);
        assert!(message.contains("missing"), "{message}");
        let hint = message.lines().last().unwrap();
        if absolute {
            assert_eq!(hint, "hint: Check the path.", "{message}");
        } else {
            assert!(
                hint.contains("Use an absolute path") && hint.contains("(cwd)"),
                "{message}"
            );
        }
    }
}

// ─── Session cache ────────────────────────────────────────────────────────────

/// Count actual file reads per call and allow changes between responses.
struct CacheIo {
    mem: MemoryIo,
    reads: usize,
    counts: Vec<usize>,
    after_call: fn(usize, &mut MemoryIo),
}

impl Env for CacheIo {
    fn var(&self, name: &str) -> Option<String> {
        Env::var(&self.mem, name)
    }
}

impl CliIo for CacheIo {
    fn write_stdout(&mut self, text: &str) {
        self.mem.write_stdout(text);
        self.counts.push(std::mem::take(&mut self.reads));
        // Response zero is the initialize handshake.
        (self.after_call)(self.counts.len() - 1, &mut self.mem);
    }
    fn write_stderr(&mut self, text: &str) {
        self.mem.write_stderr(text);
    }
    fn read_stdin(&mut self, max_bytes: u64) -> Result<Vec<u8>, StdinError> {
        self.mem.read_stdin(max_bytes)
    }
    fn read_stdin_line(&mut self, max_bytes: u64) -> Result<Option<Vec<u8>>, StdinError> {
        self.mem.read_stdin_line(max_bytes)
    }
    fn read_file(&mut self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.reads += 1;
        self.mem.read_file(path)
    }
    fn write_file(&mut self, path: &Path, data: &[u8]) -> std::io::Result<()> {
        self.mem.write_file(path, data)
    }
    fn stat(&mut self, path: &Path) -> std::io::Result<Option<FileStat>> {
        self.mem.stat(path)
    }
    fn realpath(&mut self, path: &Path) -> std::io::Result<PathBuf> {
        self.mem.realpath(path)
    }
    fn cwd(&self) -> PathBuf {
        self.mem.cwd()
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
        None
    }
    fn now(&mut self) -> std::io::Result<SystemTime> {
        self.mem.now()
    }
    fn make_temp_dir(&mut self) -> std::io::Result<PathBuf> {
        self.mem.make_temp_dir()
    }
    fn open_file(&mut self, path: &Path) -> std::io::Result<()> {
        self.mem.open_file(path)
    }
    fn viewer_bundle(&mut self, part: ViewerBundle) -> Result<Cow<'static, str>, ViewerMissing> {
        self.mem.viewer_bundle(part)
    }
}

fn tracked(
    mem: MemoryIo,
    requests: &[String],
    after_call: fn(usize, &mut MemoryIo),
) -> (Vec<Value>, Vec<usize>) {
    let input = format!("{INITIALIZE}\n{INITIALIZED}\n{}\n", requests.join("\n"));
    let mut host = CacheIo {
        mem: mem.with_stdin(input),
        reads: 0,
        counts: Vec::new(),
        after_call,
    };
    assert_eq!(kgdiff::cli::run(&["mcp".to_owned()], &mut host), 0);
    let answers = host
        .mem
        .stdout
        .lines()
        .skip(1)
        .map(|line| json::parse(line).unwrap())
        .collect();
    host.counts.remove(0);
    (answers, host.counts)
}

#[test]
fn cached_pages_and_filters_match_fresh_calls_including_warnings() {
    let files = || {
        io().file("a.json", BEFORE).file(
            "b.obo",
            "format-version: 1.4\n\n[Term]\nid: X:1\nname: one\n\n[Weird]\nid: Y\n",
        )
    };
    let requests = [
        ("diff_graphs", r#""hunk_limit":1"#),
        ("list_changes", r#""offset":0,"limit":1"#),
        ("list_changes", r#""offset":1,"limit":2"#),
        (
            "list_changes",
            r#""kind":"remove","phase":"remove","node":"ada""#,
        ),
        ("diff_graphs", r#""hunk_limit":0"#),
    ]
    .map(|(tool, extra)| {
        call(
            1,
            tool,
            &format!(r#"{{"before":"a.json","after":"b.obo",{extra}}}"#),
        )
    });
    let (answers, reads) = tracked(files(), &requests, |_, _| {});
    assert_eq!(reads, [2, 0, 0, 0, 0]);
    for (answer, request) in answers.iter().zip(requests) {
        let (fresh, _) = legacy(files(), &[request]);
        assert!(
            !structured(answer)
                .get("messages")
                .unwrap()
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(json::to_string(answer), json::to_string(&fresh[0]));
    }
}

fn comparison(after: &str) -> String {
    call(
        1,
        "diff_graphs",
        &format!(r#"{{"before":"a.json","after":"{after}"}}"#),
    )
}

#[test]
fn cache_evicts_the_least_recently_used_comparison() {
    let files = io()
        .file("a.json", BEFORE)
        .file("b.json", AFTER)
        .file("c.json", AFTER)
        .file("d.json", AFTER);
    let requests = ["b.json", "c.json", "b.json", "d.json", "b.json", "c.json"].map(comparison);
    let (answers, reads) = tracked(files, &requests, |_, _| {});
    assert!(answers.iter().all(|answer| !is_error(answer)));
    assert_eq!(reads, [2, 2, 0, 2, 0, 2]);
}

#[test]
fn cache_invalidates_equal_length_rewrites_and_respects_a_lower_limit() {
    let files = io().file("a.json", BEFORE).file("b.json", BEFORE);
    let (answers, reads) = tracked(files, &vec![comparison("b.json"); 4], |n, mem| {
        if n == 1 {
            // MemoryIo keys are strings. PathBuf::join keeps the leading / of /work on Windows.
            let path = kgdiff::inputs::resolve_path(mem, "b.json").unwrap();
            mem.write_file(Path::new(&path), BEFORE.replace("Ada", "Eva").as_bytes())
                .unwrap();
        } else if n == 3 {
            mem.env.insert("KGDIFF_MAX_INPUT".into(), "1".into());
        }
    });
    assert_eq!(reads, [2, 2, 0, 0]);
    assert_eq!(
        structured(&answers[0]).get("identical"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        structured(&answers[1]).get("identical"),
        Some(&Value::Bool(false))
    );
    assert!(is_error(&answers[3]));
    assert!(text(&answers[3], 0).contains("too large"));
}

#[test]
fn cache_bypasses_recent_and_future_modification_times() {
    let mut files = io().file("a.json", BEFORE).file("b.json", AFTER);
    files.now = Ok(SystemTime::UNIX_EPOCH);
    let (answers, reads) = tracked(files, &vec![comparison("b.json"); 5], |n, mem| {
        if n == 1 || n == 3 {
            mem.now = Ok(SystemTime::UNIX_EPOCH
                + std::time::Duration::from_millis(if n == 1 { 500 } else { 2000 }));
        }
    });
    assert!(answers.iter().all(|answer| !is_error(answer)));
    assert_eq!(reads, [2, 2, 2, 2, 0]);
}

#[test]
fn cache_distinguishes_diff_options_formats_and_inline_bytes() {
    let request = |text: &str, extra: &str| {
        call(
            1,
            "diff_graphs",
            &format!(
                r#"{{"before":"a.json","after_text":{},"after_format":"json"{extra}}}"#,
                quoted(text)
            ),
        )
    };
    let base = request(AFTER, "");
    for extra in [
        r#","before_format":"json""#,
        r#","match":"similarity""#,
        r#","threshold":0.7"#,
        r#","hierarchy":["contains"]"#,
        r#","edge_identity":"id""#,
        r#","ignore_attrs":["note"]"#,
    ] {
        let (answers, reads) = tracked(
            io().file("a.json", BEFORE),
            &[base.clone(), request(AFTER, extra), base.clone()],
            |_, _| {},
        );
        assert!(!is_error(&answers[1]), "{}", text(&answers[1], 0));
        assert_eq!(reads, [1, 1, 0], "{extra}");
    }
    let (answers, reads) = tracked(
        io().file("a.json", BEFORE),
        &[
            base.clone(),
            request(&AFTER.replace("Ada", "Eva"), ""),
            base,
        ],
        |_, _| {},
    );
    assert_eq!(reads, [1, 1, 0]);
    assert_ne!(text(&answers[0], 0), text(&answers[1], 0));
}

#[test]
fn failed_comparisons_do_not_evict_cached_results() {
    let files = io()
        .file("a.json", BEFORE)
        .file("b.json", AFTER)
        .file("c.json", BEFORE)
        .file("bad.json", "{");
    let requests = [
        "b.json", "c.json", "bad.json", "bad.json", "b.json", "c.json",
    ]
    .map(comparison);
    let (answers, reads) = tracked(files, &requests, |_, _| {});
    assert!(is_error(&answers[2]) && is_error(&answers[3]));
    assert_eq!(reads, [2, 2, 2, 2, 0, 0]);
}
