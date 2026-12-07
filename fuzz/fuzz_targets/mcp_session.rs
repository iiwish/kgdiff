//! `kgdiff mcp` over a whole session: the input is what the client writes on stdin (one JSON-RPC
//! message per line, framing included), served by `kgdiff::cli::run` with the in-memory
//! `MemoryIo`. The working directory holds a few small graphs (JSON, Turtle / N-Triples, OBO), so
//! `diff_graphs`, `list_changes` and `write_report` (with paths or graphs passed as text) reach the
//! read, diff, Markdown, hunk and HTML paths, not only the argument errors; `MemoryIo` injects a
//! stand-in viewer bundle, so `write_report` succeeds without the `embed-viewer` feature. Nothing
//! reaches the real file system or the network.
//!
//! Asserts the server's contract:
//! - it never panics, a tool call's included: libfuzzer-sys installs a panic hook that aborts
//!   before unwinding, so the `catch_unwind` around tool calls in `mcp.rs` catches nothing here
//!   and a panic is reported as a crash. In case that ever changes, a result whose text starts
//!   as the message of a caught panic does ("error: Unexpected error: ") fails too. Only the
//!   start counts: a message quotes what the client sent, so the words may appear inside one;
//! - it never hangs (libFuzzer's `-timeout`) and ends with exit code 0 when stdin closes;
//! - stdout is whole lines, each one complete JSON value: a JSON-RPC 2.0 object with an `id`,
//!   and at most one per line read;
//! - it writes no file except the report of a successful `write_report` (the `path` of its
//!   structured content), and opens nothing.
#![no_main]

use kgdiff::testing::MemoryIo;
use kgdiff_core::js::{Value, json};
use libfuzzer_sys::fuzz_target;

const CWD: &str = "/work";

/// The graphs a session can name, relative to the working directory.
const FILES: [(&str, &str); 6] = [
    (
        "a.json",
        include_str!("../../conformance/cases/edge-identity-id/before.json"),
    ),
    (
        "b.json",
        include_str!("../../conformance/cases/edge-identity-id/after.json"),
    ),
    (
        "a.ttl",
        include_str!("../../conformance/cases/rdf-turtle-ntriples/before.ttl"),
    ),
    (
        "b.nt",
        include_str!("../../conformance/cases/rdf-turtle-ntriples/after.nt"),
    ),
    (
        "a.obo",
        include_str!("../../conformance/cases/obo-variants/before.obo"),
    ),
    (
        "b.obo",
        include_str!("../../conformance/cases/obo-variants/after.obo"),
    ),
];

/// How `mcp.rs` starts the text of a tool call that panicked.
const CAUGHT_PANIC: &str = "error: Unexpected error: ";

fuzz_target!(|data: &[u8]| {
    let mut io = MemoryIo::new(CWD);
    for (path, content) in FILES {
        io = io.file(path, content);
    }
    io = io.with_stdin(data);

    let code = kgdiff::cli::run(&["mcp".to_owned()], &mut io);
    assert_eq!(code, 0, "stderr: {}", io.stderr);

    assert!(
        io.stdout.is_empty() || io.stdout.ends_with('\n'),
        "stdout ends inside a line"
    );
    let lines_read = data.split(|&b| b == b'\n').count();
    let mut answers = 0;
    let mut reports = Vec::new();
    for line in io.stdout.lines() {
        answers += 1;
        let Ok(answer) = json::parse(line) else {
            panic!("not one JSON value: {line}");
        };
        let Some(answer) = answer.as_object() else {
            panic!("not an object: {line}");
        };
        assert_eq!(
            answer.get("jsonrpc").and_then(Value::as_str),
            Some("2.0"),
            "{line}"
        );
        assert!(answer.contains_key("id"), "no id: {line}");
        let result = answer.get("result");
        let text = result
            .and_then(|r| r.get("content"))
            .and_then(Value::as_array)
            .and_then(|blocks| blocks.first())
            .and_then(|block| block.get("text"))
            .and_then(Value::as_str);
        assert!(
            !text.is_some_and(|t| t.starts_with(CAUGHT_PANIC)),
            "a tool call panicked: {line}"
        );
        if result.and_then(|r| r.get("isError")) == Some(&Value::Bool(false))
            && let Some(path) = result
                .and_then(|r| r.get("structuredContent"))
                .and_then(|s| s.get("path"))
                .and_then(Value::as_str)
        {
            reports.push(path.to_owned());
        }
    }
    assert!(
        answers <= lines_read,
        "{answers} answers to {lines_read} lines"
    );
    for (path, _) in &io.written {
        assert!(
            reports.contains(path),
            "wrote {path}, not the output of a successful write_report"
        );
    }
    assert!(io.opened.is_empty(), "opened {:?}", io.opened);
});
