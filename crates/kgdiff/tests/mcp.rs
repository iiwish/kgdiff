//! `kgdiff mcp`: the protocol (both eras), the two tools on the example datasets against the
//! command line's own outputs, tool errors, and a whole session through the real binary.

mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{CWD, dataset, io, repo, run_with};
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
fn lists_the_two_tools_with_their_schemas() {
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
    assert_eq!(names, ["diff_graphs", "write_report"]);
    for tool in tools {
        let schema = tool.get("inputSchema").unwrap();
        assert_eq!(schema.get("type").and_then(Value::as_str), Some("object"));
        assert!(
            schema
                .get("properties")
                .and_then(|p| p.get("before"))
                .is_some()
        );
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
        "relative paths resolve against /work",
        "stdin carries the protocol",
        "Missing \"after\"",
        "Unknown argument \"bogus\"",
        "Did you mean \"similarity\"?",
        "--threshold",
        "\"hunk_limit\" is a whole number",
        "\"hierarchy\" is a list of strings",
        "Missing \"output\"",
    ];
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
