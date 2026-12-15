# Roadmap: what is planned, and what waits for what

The [README](../README.md#roadmap) says where kgdiff is going in a paragraph. This page is the
working list behind it: what the next patch release holds, what is gathered for the next
breaking release and why each item has to wait for it, and what is not scheduled. It is kept
with the code, and a pull request that settles an item removes it here.

Rules that decide where an item goes ([Versioning](versioning.md)): a patch release (0.12.x)
carries fixes and additions, breaks no public API and changes no output byte; a change that
breaks the API, or that changes what kgdiff writes for an input it already reads, waits for the
next minor (0.13). Patch releases come on Tuesdays, and on Thursdays when a fix that users run into or an
addition a host is waiting for is ready ([Releasing](releasing.md#day-to-day)).

Last reviewed 2026-12-15, after 0.12.8.

## Released

- **[0.12.8](https://github.com/iiwish/kgdiff/releases/tag/v0.12.8)** (2026-12-15):
  `kgdiff mcp` filters `list_changes` by `kind`, `phase` and exact `node` ID before
  pagination. Several outputs can share `/dev/null` or Windows `NUL`; other files and
  inputs stay protected.
- **ODK integration** ([#17](https://github.com/iiwish/kgdiff/issues/17)):
  [Review an ODK ontology](guide/odk.md) ([简体中文](zh/guide/odk.md)) covers edit files,
  release comparisons and a pull request workflow alongside ROBOT.
- **Native distribution:** seven archives, installers and SHA-256 checksums on GitHub
  Releases. `brew install iiwish/tap/kgdiff` installs the CLI on macOS and Linux.
  [The tap](https://github.com/iiwish/homebrew-tap/actions/workflows/sync-kgdiff.yml)
  checks every six hours and on request. Both platforms must pass installation tests
  before the tap commits an update. Repeated checks of 0.12.8 produced no commits.
- **[MCP clients](https://github.com/iiwish/kgdiff/issues/13)** (experimental): on macOS,
  the TypeScript client 2.5.0 called all three tools on 0.12.8 from npm, PyPI and
  Homebrew, both with MCP 2026-07-28 (no `initialize`) and with the 2025-11-25 handshake.
  Inspector 2.19.0 and the Python client 2.3.0 also called all three tools without a
  handshake. Claude Code 2.1.347 passed a local connection check only. The
  [guide](guide/agent-review.md) covers setup, inline graphs, filters and paging.
- **0.12.7** (2026-12-10): `kgdiff mcp` takes a graph as text and has a third tool,
  `list_changes`, for the hunks a page at a time; `NUL` is an output on Windows; `--kgcl` writes
  a change of an OBO term's subsets as commands
  ([release notes](https://github.com/iiwish/kgdiff/releases/tag/v0.12.7)).
- **0.12.6** (2026-12-07): `--kgcl` writes a node that is no longer deprecated as a comment,
  since OAK applies no `unobsolete`; `kgdiff mcp` in the README's quick start, and a fuzz target
  for the messages it reads
  ([release notes](https://github.com/iiwish/kgdiff/releases/tag/v0.12.6)).
- **0.12.5** (2026-12-01): `kgdiff mcp`, an MCP server for an agent to review the graph edits
  it makes (experimental), and a guide to comparing two Microsoft GraphRAG runs
  ([release notes](https://github.com/iiwish/kgdiff/releases/tag/v0.12.5)).
- **0.12.4** (2026-11-24): `--kgcl`, the changes as KGCL commands (experimental); outputs to
  `/dev/null` and other files that are not regular files; in `@kgdiff/scene`, a later report's
  unknown node shape passed over and a hidden edge's color that parses
  ([release notes](https://github.com/iiwish/kgdiff/releases/tag/v0.12.4)).
- **0.12.3** (2026-11-19): a delta that did not apply to its own base, `apply --verify-target`,
  `DiffResult` lookups, large integers in GraphML and GEXF, the sidebar's 28 px buttons, and
  what the two hosts asked of `@kgdiff/scene` and `@kgdiff/g6`
  ([release notes](https://github.com/iiwish/kgdiff/releases/tag/v0.12.3)).
- **0.12.2** (2026-11-17): shell completions, GraphML and GEXF, the canvas's focus ring and the
  region instead of a nested main landmark.

## 0.12.x follow-ups

- **Two property tests were slow** in a pre-release run on 2026-11-18, past their 5 s limit on a
  busy machine. Not reproduced on 2026-11-24: `packages/core/test/properties.test.ts` runs in
  about 3.4 s, its slowest test in 122 ms, and they have not failed in CI. Nothing to do unless
  it happens again; then note which tests and the value of `KGDIFF_PROPERTY_RUNS`.
- **GEXF as NetworkX writes it**: node and edge attributes named `start`, `end` and `pid` are
  written as XML attributes, where kgdiff reads them as time and hierarchy and drops the
  values, with a warning. Undecided whether to keep them as fields.
- **Fixtures written by yEd and Gephi.** The NetworkX fixtures of the GraphML and GEXF readers
  are what NetworkX 3.7 writes (#165); nothing was run through yEd or Gephi.
- **KGCL export, after its first release** (#10, experimental): OAK 0.7.5 (`runoak apply`,
  simpleobo) applied the commands of the `ontology-release` example in both directions, and what
  was left differed only by what the comments say; `unobsolete` stopped it and is a comment
  since 0.12.6. pronto applied them one way and stops at `delete X` the other. Not tried: sqldb
  and the rest of OAK's implementations, a large ontology, OWL inputs. Of the attribute
  changes only OBO subset membership is a command (`add X to subset S`, `remove X from subset S`,
  since 0.12.7);
  the rest stay comments: KGCL has no command for xrefs, `consider` or `namespace`, and simpleobo
  raises `NotImplementedError` at `change annotation` (a `comment` change), which stops `runoak
  apply`. There is no `toKgcl` in JavaScript.
- **[MCP paths](https://github.com/iiwish/kgdiff/issues/13):** decide whether a client
  needs root selection in addition to absolute paths. Relative paths resolve against the
  server's working directory, even when the client offers roots. Graph writes such as
  `apply_delta` need a separate discussion.
- **Native distribution.** Verify both the shell and PowerShell installers.
  [Releasing](releasing.md#native-binaries-and-crates) covers release assets and tap sync.

## 0.13, the next breaking release

Not before the end of December 2026: a breaking release comes no more often than about every
six to eight weeks, and 0.12.0 was 2026-11-13. Three of these are about what a graph holds
(direction, ids, edge identity) and are designed together, before any of them is written, in
[RFC 0004](rfcs/0004-what-a-graph-holds.md) (accepted, not started).

| Item                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Why it waits for 0.13                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| **Direction is part of an edge.** GraphML and GEXF use an edge's direction only to order its ends and then drop it, so an edge that becomes undirected, or `mutual`, compares as unchanged when its ends were written in order, and as a removed and an added edge when they were not. Node-link JSON's `directed: false` is not read at all (under `links` or, as NetworkX 3.7 writes by default, `edges`), and its undirected edges keep their ends as written, unlike GraphML's. graphology's undirected edges carry an `undirected` attribute, but the graph's `options.type` is not read. Decided in RFC 0004: an `undirected: true` attribute in every format, with the ends in order. | Changes the graph, and so the hash, of every undirected input                   |
| **Whole numbers as ids beyond 2^53.** JSON ids `9007199254740992` and `…993` are one double and become one node (reported as a duplicate declaration); edge ids, numeric ends and attribute values lose their digits the same way. Decided in RFC 0004: keep their digits, as text.                                                                                                                                                                                                                                                                                                                                                                                                          | Refusing breaks inputs that are read today; keeping digits changes their output |
| **A graph file says how its edges are identified.** A graph written with edges identified by id and read back with the default loses the parallel edges that differ only in their id (with a warning): `kgdiff.graph` does not record the identity. Decided in RFC 0004: an optional `edgeIdentity` member.                                                                                                                                                                                                                                                                                                                                                                                  | A member of the graph document; may turn out to be an addition                  |
| **`DiffResult` behind accessors** (Rust). Its vectors are public and its lookups index them lazily: changing a vector after a lookup makes the next one miss (#155). Read-only accessors, as `KGraph` has.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Removes public fields                                                           |
| **`CliIo` in Rust's idiom** (`columns() -> Option<f64>`, `now() -> String`, paths as `&str`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Changes a public trait (marked experimental)                                    |
| **`entity_type` as a type field** (what LightRAG calls an entity's type).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Changes the output for JSON inputs that have such a field                       |
| **Parallel edges under `--ignore-attr`.** Copies of an edge that differ only in an ignored attribute are not paired first as identical, because the comparison includes the ignored attributes: two copies whose ignored attribute is swapped are reported as two modified edges. The delta is right and applies.                                                                                                                                                                                                                                                                                                                                                                            | Changes the diff reported for such inputs                                       |

## Not scheduled

- **The plain view of one graph (RFC 0003, part 4c) and groups in the layout (part 4d).** Both
  were asked for by Semlia when kgdiff was to draw its ontology map; it now draws that map
  itself, and no host asks for either. They were planned for 0.13 and 0.14 and left the plan on
  2026-11-18 ([RFC 0003, Revision 2026-11-18](rfcs/0003-embedding-hosts.md#revision-2026-11-18));
  they come back when a host needs them.
- **Partitions**: which layer or subgraph a node belongs to, so that changing it is a move
  (asked by kgstrata; [RFC 0003, Revision 2026-11-17](rfcs/0003-embedding-hosts.md#revision-2026-11-17)).
  A new kind of change in the diff model; to be designed with part 4d if either is taken up.
- A Python API and Jupyter (#14), Cytoscape.js (#12) and Sigma.js adapters, RDF Patch export,
  accepting or rejecting hunks into a filtered delta, three-way merge, a Web Worker pipeline
  and a WebGL renderer, a third UI language (#15).

## Hosts

What the two embedding hosts use, since it decides the above.

- **Semlia** (pinned to 0.12.1; 0.12.2 needs no change): `layout_graph`, `layout_diff_on`,
  `report_payload_with`, the report's `shapes`, and `@kgdiff/g6` with `@kgdiff/scene` for its
  change view, which can drop four workarounds with 0.12.3 (#158). It does not use the
  renderer, `addLayer` or the composed elements. Of the experimental APIs, node shapes are the
  one a host has used, and they were enough.
- **kgstrata** (pinned to 0.12.1; a concept page, not published): `diff`, `buildScene` and the
  frame resolver, drawn in 3D by its own renderer. With 0.12.3 it can drop three workarounds:
  the layout object it fakes, the search for the node nearest to a glyph, and its own colour
  parser.

## Conditions for 1.0

The five conditions are in the [README](../README.md#roadmap). Where they stand:

1. A real host for about a month: Semlia has run on 0.12.1 since mid-November 2026.
2. Experimental APIs used or settled: node shapes used; `addLayer` and the embedding interface
   of the `kgdiff` crate not used by anyone.
3. The Python API settled, or only the command line promised: only the command line is shipped
   (`pykgdiff`); not stated as the promise yet.
4. The accessibility review: done. Checks in Chrome and a pass with VoiceOver by the maintainer;
   three things were fixed in 0.12.2 and 0.12.3 ([#16](https://github.com/iiwish/kgdiff/issues/16), closed 2026-11-18).
   Not done: a review by someone who uses a screen reader every day.
5. No breaking change for about a month or two minor releases: 0.13 will restart this.
