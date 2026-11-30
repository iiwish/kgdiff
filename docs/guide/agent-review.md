# Review an agent's graph edits

An AI agent that edits a knowledge graph can check its own change with kgdiff before it shows
it to you. `kgdiff mcp` is a [Model Context Protocol](https://modelcontextprotocol.io/) server
on standard input and output: Claude Code, Cursor and other MCP clients start it, and the agent
calls two tools that compare two versions of a graph file.

`kgdiff mcp` is **experimental**: its tools, their arguments and their results may change in a
minor release ([Versioning](../versioning.md#experimental-apis)). It needs kgdiff 0.12.5 or
later.

## Set it up

The server is the `kgdiff` binary, so any way of installing kgdiff works. With Node.js, `npx`
fetches it when the client starts the server.

Claude Code, for the current project:

```sh
claude mcp add --scope project kgdiff -- npx -y @kgdiff/cli mcp
```

This writes `.mcp.json` at the root of the project. Other clients take the same entry in their
configuration file, for example `.cursor/mcp.json` in Cursor:

```json
{
  "mcpServers": {
    "kgdiff": {
      "command": "npx",
      "args": ["-y", "@kgdiff/cli", "mcp"]
    }
  }
}
```

With kgdiff installed (`npm install --global @kgdiff/cli`, `pipx install pykgdiff` or
`cargo install kgdiff`), use `"command": "kgdiff", "args": ["mcp"]` instead. Without Node.js,
`"command": "uvx", "args": ["--from", "pykgdiff", "kgdiff", "mcp"]` runs it from PyPI.

## The tools

**`diff_graphs`** compares two graph files and returns:

- the Markdown summary that `kgdiff --markdown` writes: what changed, grouped into hunks
  (merges, splits, moves, renames, added and removed nodes and edges), watched attributes first;
- the counts as structured content: `identical`, `hunks` (`total`, `listed`, `omitted`), the
  `stats` of `kgdiff --json`, and `messages`, the warnings the command line prints on stderr.

**`write_report`** writes the interactive HTML report of two graph files, as
`kgdiff <before> <after> -o <output>`, and returns its absolute path, for when a person should
look at the change.

Both take `before` and `after` (file paths) and the main diff options, with the names, values
and defaults of the command line's flags: `format` (`--format`), `match` (`--match`),
`threshold` (`--threshold`), `hierarchy` (`--hierarchy`, a list) and `ignore_attrs`
(`--ignore-attr`, a list). `write_report` also takes `output` (required) and `title`.

`diff_graphs` lists at most `hunk_limit` hunks (default 100, as `--markdown`; 0 lists all), so
that a large change does not fill the agent's context. The Markdown then ends with how many
more there are, and `hunks.omitted` has the number.

An agent works best when it keeps the version before its edit, for example:

> Before you change `ontology/onto.ttl`, copy it to `/tmp/onto-before.ttl`. After the change,
> call `diff_graphs` with both files and show me its summary.

## Paths and limits

- Relative paths resolve against the directory the client starts the server in, which is
  usually the project's. Pass absolute paths when unsure. The server does not use the client's
  roots.
- `-` (stdin) is not accepted: stdin carries the protocol.
- Inputs keep the command line's size limit (`KGDIFF_MAX_INPUT`, 1 GiB by default; set it in the
  server's `env`), and gzip-compressed files and UTF-16 work as they do there.
- The server reads the two input files and, for `write_report`, writes the output file; it
  never uses the network. Like `-o`, `write_report` replaces an existing file at `output` but
  refuses to write over one of its inputs.
- A failing call (a file that does not exist, an unknown option value, an input over the limit)
  returns a tool result marked as an error, with the message and hint the command line would
  print, so the agent can correct the call.

## Protocol

`kgdiff mcp` implements MCP 2026-07-28 and, for clients that open with `initialize`, the
revisions 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05. It has tools only: no resources,
prompts, roots or sampling. It writes protocol messages on stdout, one per line, and a single
line on stderr when it starts. It exits when the client closes its stdin. `kgdiff help mcp`
summarises this page.

## Not yet

Inline graph text instead of file paths, a `list_changes` tool with filters, and any tool that
writes a graph (such as applying a delta) are not part of it. [Issue #13](https://github.com/iiwish/kgdiff/issues/13)
is where to discuss them.
