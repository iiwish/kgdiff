# Review an agent's graph edits

An AI agent that edits a knowledge graph can check its own change with kgdiff before it shows
it to you. `kgdiff mcp` is a [Model Context Protocol](https://modelcontextprotocol.io/) server
on standard input and output: Claude Code, Cursor and other MCP clients start it, and the agent
calls three tools that compare two versions of a graph file.

`kgdiff mcp` is **experimental**: its tools, their arguments and their results may change in a
minor release ([Versioning](../versioning.md#experimental-apis)). It needs kgdiff 0.12.5 or
later; `list_changes` and graphs passed as text need 0.12.7. The `kind`, `phase` and `node`
filters need 0.12.8. Check `tools/list` for the arguments a server supports.

## Set it up

The server is the `kgdiff` binary, so any way of installing kgdiff works. With Node.js, `npx`
fetches it when the client starts the server.

Claude Code, for the current project:

```sh
claude mcp add --scope project kgdiff -- npx -y @kgdiff/cli mcp
```

This writes `.mcp.json` at the root of the project. Check the connection with
`claude mcp get kgdiff`. If it says `Pending approval`, start `claude` in the project and
review the server command before approving it. Other clients take the same entry in their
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

With kgdiff installed (`brew install iiwish/tap/kgdiff`, `npm install --global @kgdiff/cli`,
`pipx install pykgdiff` or `cargo install kgdiff`), use `"command": "kgdiff", "args": ["mcp"]`
instead. Without Node.js, `"command": "uvx", "args": ["--from", "pykgdiff", "kgdiff", "mcp"]`
runs it from PyPI.

## The tools

**`diff_graphs`** compares two graph files and returns:

- the Markdown summary that `kgdiff --markdown` writes: what changed, grouped into hunks
  (merges, splits, moves, renames, added and removed nodes and edges), watched attributes first;
- the counts as structured content: `identical`, `hunks` (`total`, `listed`, `omitted`), the
  `stats` of `kgdiff --json`, and `messages`, the warnings the command line prints on stderr.

**`list_changes`** compares two graph files as `diff_graphs` does and returns the hunks as
data, a page at a time, for a change too large to read in the Markdown. Each hunk is the one
`kgdiff --json` writes in `hunks` (`id`, `kind`, `phase`, `anchor`, `nodes`, `edges`, `context`,
`ops`, `requires`, `summary`, `order`), with three more fields: `title` and `subtitle`, the line
the summaries list, and `changes`, the ops of `delta.ops` that its `ops` point to. The hunks come
in the order of `--json`, which is the review order (`order` is the index).

**`write_report`** writes the interactive HTML report of two graph files, as
`kgdiff <before> <after> -o <output>`, and returns its absolute path, for when a person should
look at the change.

All three take `before` and `after` (file paths) and the main diff options, with the names,
values and defaults of the command line's flags: `format` (`--format`), `before_format` and
`after_format` (`--before-format`, `--after-format`), `match` (`--match`), `threshold`
(`--threshold`), `hierarchy` (`--hierarchy`, a list) and `ignore_attrs` (`--ignore-attr`, a
list). `write_report` also takes `output` (required) and `title`.

`diff_graphs` lists at most `hunk_limit` hunks (default 100, as `--markdown`; 0 lists all), so
that a large change does not fill the agent's context. The Markdown then ends with how many
more there are, and `hunks.omitted` has the number. To read all of them, call `list_changes`.

### Filters and pages of `list_changes`

To see just the relation changes involving `ENTERPRISE` in the example, call `list_changes`
with these arguments:

```json
{
  "before": "examples/datasets/enterprise-kg/before.json",
  "after": "examples/datasets/enterprise-kg/after.json",
  "kind": "relations",
  "node": "ENTERPRISE"
}
```

Each filter is optional. A hunk must match **all** the filters supplied:

- `kind`: `add`, `remove`, `merge`, `split`, `modify` or `relations`.
- `phase`: `remove`, `restructure`, `modify` or `add`. A move can have kind `modify` and phase `restructure`.
- `node`: an exact union node ID (the after ID, otherwise the before ID), not a label.
  It can be in `nodes` or `context`, so an unchanged endpoint of a changed relation counts.

Filtering selects whole hunks before paging. `total`, `offset` and `next_offset` count matches;
`order`, `requires` and `ops` still refer to the full diff. Keep the same filters between pages.
A filtered `total` of 0 means no matches, not necessarily identical graphs.

`list_changes` takes `offset` (default 0) and `limit` (default 50, at most 200) and returns
`total`, `offset`, `next_offset` (the `offset` of the next page, `null` after the last one),
`hunks` and `messages`. The server keeps nothing between calls, so each page computes the diff
again: the same inputs give the same pages, and the files must not change between pages. An
`offset` past the end returns no hunks.

### A graph as text

Instead of `before` or `after`, a side can be passed as text in `before_text` or `after_text`,
so that the agent need not write a file first. The text is the content of the file, and it
needs a format other than `auto`, in `format` or in that side's `before_format` /
`after_format`, since there is no file name to detect it from. A side takes a path or a text,
not both; one side can be a file and the other text. Messages and the default title call a
side passed as text by its argument (`before_text`), and a report's output cannot be named
that way. Nothing is written to disk. A request is at most 4 MiB, so larger graphs go in
files.

An agent works best when it keeps the version before its edit, for example:

> Before you change `ontology/onto.ttl`, copy it to `/tmp/onto-before.ttl`. After the change,
> call `diff_graphs` with both files and show me its summary.

## Paths and limits

- Relative paths resolve against the directory the client starts the server in, which is
  usually the project's. Pass absolute paths when unsure. The server does not use the client's
  roots.
- `-` (stdin) is not accepted: stdin carries the protocol.
- Inputs keep the command line's size limit (`KGDIFF_MAX_INPUT`, 1 GiB by default; set it in the
  server's `env`), and gzip-compressed files and UTF-16 work as they do there. A graph passed
  as text keeps that limit too, inside the 4 MiB of a request.
- The server reads the input files and, for `write_report`, writes the output file; it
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

The server does not use client roots or write graphs (for example, by applying a delta).
Discuss these features in [issue #13](https://github.com/iiwish/kgdiff/issues/13).
