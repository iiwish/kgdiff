# RFC 0004: What a graph holds (direction, big ids, edge identity)

- **Status:** Accepted. Nothing is implemented; the [decisions](#open-decisions) D-1 to D-9 are
  taken as proposed (2026-12-08).
- **Date:** 2026-12-08.
- **Release:** 0.13, the next breaking release, not before the end of December 2026
  ([Roadmap](../roadmap.md#013-the-next-breaking-release)).
- **Affects:** the readers of `kgdiff-formats` (GraphML, GEXF, JSON), `kgdiff-core`'s JSON parser
  (an option) and `graph_to_json`, the `kgdiff` CLI and `kgdiff mcp` (which edge identity a
  diff uses), `@kgdiff/core`'s `graphToJSON` and `graph.v1.json`, `@kgdiff/compute`. No document
  changes its version. The model (`KGNode`, `KGEdge`, `KGraph`) and the delta do not change.

## Summary

Three items of the 0.13 table are about what kgdiff reads into a graph:

| Part | What                                           | Proposed answer                                        |
| ---- | ---------------------------------------------- | ------------------------------------------------------ |
| 1    | Direction is part of an edge                   | An `undirected: true` attribute, in every format       |
| 2    | Whole numbers beyond 2^53 as ids               | Keep their digits, as text, as GraphML already does    |
| 3    | A graph file says how its edges are identified | An optional `edgeIdentity` member of `kgdiff.graph` v1 |

Each changes the output, and so the hash, of some inputs that are read today, so all three wait
for 0.13. They are designed together because each answer constrains the others: whether an
undirected edge's identity orders its ends, whether ids need a new kind, whether recording the
identity needs a new document version ([Interactions](#interactions)).

Not covered here: the other rows of that table (`DiffResult` behind accessors, `CliIo` in Rust's
idiom, `entity_type` as a type field, parallel edges under `--ignore-attr`).

## How this was checked

Statements about today's behavior come from reading the readers (`graphml.rs`, `gexf.rs`,
`json.rs` in `crates/kgdiff-formats/src/`), `graph_json.rs` and `normalize.rs` in `kgdiff-core`,
`apply` in `crates/kgdiff/src/commands.rs`, and `docs/formats.md`. Those marked **(run)** were
also confirmed with the 0.12.6 CLI built from `main` (620e2e0) on small files. Claims about other
tools are checked against their documentation where marked, and otherwise say "not checked".

## Today

### Direction

- GraphML: an undirected edge (`edgedefault="undirected"`, or `directed="false"` on the edge)
  has its ends put in code unit order; a directed one keeps them as written. Direction is then
  dropped. A directed `a → b` that becomes undirected compares as unchanged **(run)**.
- GEXF: the same, from `defaultedgetype` or the edge's `type`. `mutual` is read as `directed`.
  Directed against `mutual`, and directed against `undirected`, compare as unchanged **(run)**.
- Both: when the written ends are not in code unit order, the same change shows as a removed and
  an added edge: directed `b → a` against undirected `b – a` is two restructured changes
  **(run)**. The roadmap's "compares as unchanged" holds only when the ends were in order.
- Node-link JSON: `directed` is not read. `directed: true` against `directed: false` compares as
  unchanged; an undirected graph written as `b – a` in JSON and in GraphML differs (JSON keeps the
  ends as written) **(run)**. NetworkX 3.7's `node_link_data` writes its edges under `edges` by
  default, not `links` ([NetworkX 3.7 docs][nx]); kgdiff reads such a file as unmarked kgdiff
  JSON, where `directed` is not read either **(run)**. When NetworkX changed the default is not
  checked.
- graphology: an edge with `undirected: true` gets an `undirected` attribute, and its ends stay as
  written; a change of direction is a modified edge (`+1 attribute`) **(run)**. The graph's
  `options.type: "undirected"` is not read: an edge without its own `undirected` is directed
  **(run)**. Whether graphology's `export()` writes `undirected: true` on every undirected edge is
  not documented on its [serialization page](https://graphology.github.io/serialization.html)
  and is not checked.

### Big ids

kgdiff's JSON parser reads every number as a double (`kgdiff_core::js::json`; `js::Value` has
only `Number(f64)`), and the reader turns a numeric id into text with `Number::toString`. Node ids
`9007199254740992` and `9007199254740993` become one node, with the warning "declared more than
once; the declarations were merged" **(run)**. Edge ids collide the same way: two edges with ids
`…992` and `…993` are merged under `--edge-identity id` **(run)**. A single big id that collides
with nothing is renamed silently: `9007199254740993` is reported as `…992` (by reading). The same
holds for numeric ends of d3 links and for attribute values. GraphML and GEXF already keep a
`long` beyond the safe range as text, "so that no digit is lost" (`docs/formats.md`).

### Edge identity

`graph_to_json` writes edge ids but no identity, and the default is `structure`. A graph that
`kgdiff apply` writes from a delta made with `--edge-identity id`, read back without the option,
has its parallel copies collapsed, with the warning "declared 2 times with identical content"
**(run)**. Only copies that differ in nothing but their id are lost; copies with different content
are kept as `#2`, `#3` (by reading `normalize.rs`). `apply` itself takes the identity from the
delta's `edgeIdentity`, so a delta still applies. `@kgdiff/compute` works around the gap by
passing a `KGraph`'s identity with the options (its module comment). The hash covers edge ids only
under `id` identity, so the same file has two hashes depending on the option.

## Design

### 1. Direction is an attribute

**Options.**

- (a) A field of the model: `KGEdge.directed`. Exact, but it changes `KGEdge` in Rust and in
  TypeScript, `edge_to_json`, the hash feed, `graph.v1.json`, the delta's edge operations and a
  new facet of a modified edge. Every consumer of the model, both renderers included, changes.
- (b) A graph-level marker (`directed: false` in meta). Cannot express mixed graphs, which
  GraphML (`directed` per edge), GEXF (`type` per edge) and graphology (`mixed`) all allow.
- (c) An edge attribute `undirected: true` on undirected edges, absent on directed ones, as the
  graphology reader already does. No model, hash or document change: the attribute is hashed and
  diffed as any other, and a change of direction is a modified edge with `+1 attribute`.

**Proposed: (c)**, in every reader:

- GraphML, GEXF, node-link (`directed: false` in a `{ nodes, links }` or unmarked
  `{ nodes, edges }` file) and graphology (`undirected: true` on the edge, or the graph's
  `options.type: "undirected"` for an edge without its own key) give `undirected: true`.
- The ends of every undirected edge are put in code unit order, in every format. This is what
  GraphML and GEXF do today; node-link and graphology join them, so one graph saved in any of
  them is the same graph ([D-2](#open-decisions)).
- GEXF's `mutual` gives `mutual: true` with the ends as written ([D-3](#open-decisions)). What
  the GEXF specification means by `mutual` is not checked here.
- A marked `kgdiff.graph` file is not reinterpreted: `undirected` there is an attribute like any
  other, and the ends are as written (kgdiff writes them already ordered).
- A file that already has an edge field named `undirected` keeps the reader's value, with a
  warning when the two differ.

**What it breaks.** The graph and its hash for every undirected input in GraphML, GEXF and
node-link JSON; the ends, and so the structural keys, of undirected graphology and node-link edges
written out of order. A 0.12 delta whose base was an undirected file no longer matches that file's
hash: `apply` refuses it unless `--no-strict`. Comparing a kgdiff JSON file written by 0.12 with a
0.13 read of the same GraphML shows every undirected edge as modified. `--ignore-attr undirected`
gives back 0.12's comparison for GraphML and GEXF (by reading; ends there are ordered already).
Nothing changes in `@kgdiff/core` or `@kgdiff/compute` beyond the parsers' output; the renderers
could later draw an undirected edge without an arrow, as an addition.

### 2. Big whole numbers keep their digits

**Options.**

- (a) Refuse: an id, an end or an edge id that is a whole number beyond the safe range is an
  error. Simple, but it refuses files that are read today and do not collide, such as those of a
  database with 64-bit ids.
- (b) Keep the digits as text. Ids are text in kgdiff already (`1` and `"1"` are one id), so this
  is not a new kind of id, only the right text.
- (c) A new number kind in `js::Value` (a big integer). `Value` is a closed, public enum
  (`docs/versioning.md`): a new variant breaks every `match` on it, in every crate and host, for
  one corner of the input.

**Proposed: (b)**, with GraphML's rule: a JSON integer literal (`/^-?\d+$/`) beyond
`Number.MAX_SAFE_INTEGER` (2^53 − 1) is read as the text of its digits. The parser gets an option
for it (an addition to `kgdiff_core::js::json::Parser`), and the graph reader turns it on. It
applies to ids and ends, and also to attribute values, as in GraphML, so that a JSON graph and its
GraphML twin stay the same graph ([D-6](#open-decisions)). Numbers with a fraction or an exponent
stay doubles.

**What it breaks.** Only inputs with such literals: their ids get the right digits, nodes that
were merged come apart, and such attribute values become text instead of a rounded number. Their
hash changes. A host that parses JSON itself and passes objects (`@kgdiff/compute`'s object
input) has lost the digits before kgdiff sees them; the docs say to pass text or strings.
TypeScript does not parse graphs since 0.11, so it needs no change.

### 3. `kgdiff.graph` records its edge identity

**Options.**

- (a) Nothing in the file; the user passes `--edge-identity id` every time (today).
- (b) An optional top-level member `"edgeIdentity": "id"` in version 1, written only when the
  identity is `id`.
- (c) Version 2 of the document, with the member required.

**Proposed: (b).** `graph_to_json` (Rust) and `graphToJSON` (TypeScript) write the member after
`version` when the graph's identity is `id`, so a `structure` graph's bytes do not change. The
reader reports it in `ParseResult` (a new field, an addition; `ParseResult` is
`#[non_exhaustive]`) and never applies it itself: `normalize` keeps taking the identity from its
options. The CLI, `kgdiff mcp` and `@kgdiff/compute`'s `diff` use it when the options name none
([D-8](#open-decisions)). `apply` keeps using the delta's.

A 0.12 reader ignores the member without a warning **(run)**, so it reads such a file as it does
today. Version 2 (c) would make 0.12 refuse the file instead, which helps nobody. One cost of (b):
`graph.v1.json` has `additionalProperties: false` at the top, so a validator with the 0.12 schema
rejects a file that carries the member (by reading); the schema gains the member in 0.13.

**What it breaks.** The bytes of a graph that `apply` or `graphToJSON` writes under `id`
identity, and the result of reading such a file without the option: its parallel edges now
survive, and its hash is the `id` hash.

## Interactions

- **Ordered ends and identity.** Under `structure` identity the key is (source, predicate,
  target), so ordering an undirected edge's ends is what makes `a – b` and `b – a` one edge. The
  key does not learn about direction; the reader decides the ends. The cost: when an edge changes
  direction and its written ends are out of order, it is a removed and an added edge, not a
  modified one. Under `id` identity it is located by its id, and is a modified edge either way.
  Making the key itself ignore order would need direction in the model, which (1c) avoids.
- **Edge ids depend on big ids.** Under `id` identity two edges whose big ids collide are merged
  today. Part 3 makes `id` identity the default for files written with it, so it relies on part 2
  for such files.
- **Big ids are strings, not a new kind.** Because ids are already text, part 2 needs no change
  to the model, to `kgdiff.graph` or to the delta, which carry ids as strings.
- **No graph-level direction in `kgdiff.graph`.** Direction travels with each edge (part 1), so
  the document needs only the one new member of part 3, and no version change. The `directed`
  member that node-link files carry is read only in files without a `kgdiff.graph` marker.
- **One hash change per input.** All three change hashes; landing them in one release means a
  user re-baselines once. The hash's own prefix (`kgdiff.graph.v1`) does not change, since what it
  hashes is unchanged; only what the readers produce is.

## Order of work

All in 0.13, not before the end of December 2026, one pull request each, in this order, so that
golden outputs are regenerated once per part and the largest change comes last:

1. **Big ids (part 2).** The parser option and the reader. Tests: the parser keeps `…992` and
   `…993` apart, and keeps `-9007199254740993`; a fraction or exponent stays a double; reader
   tests for node ids, d3 ends (as ids, and that a big number is never an index), edge ids and
   attribute values; a CLI test that the roadmap's example has two nodes and no warning; a test
   that the JSON and GraphML forms of a graph with a big `long` compare as unchanged.
2. **Edge identity (part 3).** `graph_to_json`, `graphToJSON`, `graph.v1.json`, `ParseResult`, the
   CLI, `kgdiff mcp` and `@kgdiff/compute`. Tests: `apply` under `id` then a diff without the
   option keeps the parallel edges; a `structure` graph's bytes are unchanged; Rust and TypeScript
   write the same bytes (the existing parity tests); the schema accepts the member; the precedence
   rules of D-8, including the refusal; a 0.12-written file still reads as `structure`.
3. **Direction (part 1).** The three readers. Tests per format: directed to undirected, to
   `mutual`, and back; out-of-order ends; node-link `directed: false` under `links` and under
   `edges`; graphology `options.type`; a field already named `undirected`. One cross-format test:
   the same undirected graph as GraphML, GEXF, node-link and graphology compares as unchanged in
   every pair. Then `docs/formats.md`, whose "planned for kgdiff 0.13" notes this resolves.

Each part needs a changeset that names what changes for existing inputs, and the release notes say
that 0.12 deltas of undirected or big-id inputs no longer apply strictly.

## Open decisions

| ID  | Decision                                    | Proposed                                                                                                                                          |
| --- | ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| D-1 | How direction is kept                       | An edge attribute `undirected: true`, absent when directed (graphology's), not a model field nor a graph-level marker                             |
| D-2 | Ends of undirected edges                    | In code unit order in every format, node-link and graphology included; a direction change with out-of-order ends is a removal and an addition     |
| D-3 | GEXF `mutual`                               | `mutual: true`, ends as written (its meaning in the GEXF specification is not checked)                                                            |
| D-4 | Where node-link's `directed` is read        | Any file without a `kgdiff.graph` marker that has `directed` at the top (`links` or `edges`); graphology's `options.type` likewise                |
| D-5 | NetworkX multigraph `key` in node-link JSON | Not an attribute when `multigraph: true`, as GraphML drops the keys it writes as shared ids; with a warning                                       |
| D-6 | Whole numbers beyond 2^53 − 1               | Keep their digits as text (not refuse), for ids, ends and attribute values, with GraphML's rule                                                   |
| D-7 | How `kgdiff.graph` records edge identity    | Optional `edgeIdentity` member in version 1, written only for `id`; no version 2                                                                  |
| D-8 | Which identity a diff uses                  | An explicit option wins; otherwise the files' member; if the two files disagree, refuse (exit 2) and name `--edge-identity`; `apply`: the delta's |
| D-9 | An existing edge field named `undirected`   | The reader's value wins, with a warning when they differ                                                                                          |

## References

- [Roadmap, 0.13](../roadmap.md#013-the-next-breaking-release): the items and why they wait
- [formats.md](../formats.md): direction in GraphML and GEXF, big `long` values, kgdiff JSON
- [delta-format.md](../delta-format.md): `edgeIdentity` and `hash` in a delta
- [versioning.md](../versioning.md): what a minor release may change; `js::Value` is closed
- [RFC 0002](./0002-rust-compute-core.md): why parsing is Rust-only since 0.11
- NetworkX [`node_link_data`][nx] (3.7), graphology
  [serialization](https://graphology.github.io/serialization.html)

[nx]: https://networkx.org/documentation/stable/reference/readwrite/generated/networkx.readwrite.json_graph.node_link_data.html
