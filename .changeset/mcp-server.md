---
'@kgdiff/cli': patch
---

An MCP server (experimental, #13): `kgdiff mcp` serves the Model Context Protocol on stdin and stdout, for an AI agent to review the graph edits it makes. It has two tools. `diff_graphs` compares two graph files and returns the Markdown of `kgdiff --markdown` with the `stats` of `--json`, listing at most `hunk_limit` hunks (default 100). `write_report` writes the HTML report of `-o` and returns its path. Both take the file paths and the options `format`, `match`, `threshold`, `hierarchy` and `ignore_attrs`, with the values of the flags of the same name; relative paths resolve against the server's working directory, `KGDIFF_MAX_INPUT` applies, and nothing is fetched from the network. It implements MCP 2026-07-28 and, for clients that open with `initialize`, 2025-11-25 back to 2024-11-05. Set it up in Claude Code with `claude mcp add kgdiff -- npx -y @kgdiff/cli mcp`; the guide "Review an agent's graph edits" has other clients.

`mcp` is a command as the first argument, like `apply`, `help` and `completion`: to compare a file of that name, write it as a path (`./mcp`). The help, the completion scripts and the hint of an unknown help topic name it.

For the Rust crates: `kgdiff_report::MarkdownOptions` has a `hunk_limit` (default `MARKDOWN_HUNK_LIMIT`, as before), and `kgdiff::io::CliIo` has `read_stdin_line`, with a default implementation.
