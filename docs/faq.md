# FAQ

## Does kgdiff upload my data?

No. The CLI runs on your machine, and the playground and the viewer compute in your browser.
kgdiff does not fetch anything either: remote JSON-LD contexts are refused and external entities
in RDF/XML are never loaded. Reports are single files that work offline.

## How large can my graphs be?

The diff engine handles graphs with hundreds of thousands of nodes: the budget for 100,000 nodes
and 300,000 edges with exact ids is under 2 seconds. Memory grows with the size of the graphs and
with how much changed; expect several gigabytes around a million triples, with JSON and HTML sometimes
reaching similar peaks. For very large graphs, `--stat` and `--markdown` are the lightest outputs, and
the viewer opens with Changes only on. [Architecture: budgets](./architecture.md#budgets) lists the
targets.

### How long does a local run take?

These measurements use a release build of kgdiff 0.12.8 with the default `--match auto` on an Apple M5 with 32 GiB running macOS 27.0.1. Each cell gives median wall time in seconds / median peak RSS in MiB over three separate runs. Timing covers reading, parsing, diffing and output. It excludes opening the report in a browser. File caches were left warm and machine load can affect the results.

| Input    | Nodes           | Edges             | `--stat`     | `--json -`    | HTML          | HTML bytes |
| -------- | --------------- | ----------------- | ------------ | ------------- | ------------- | ---------- |
| HP       | 20,482 → 20,606 | 24,436 → 24,546   | 0.84 / 222.8 | 0.97 / 263.2  | 1.22 / 280.0  | 3,678,133  |
| MONDO    | 64,817 → 64,851 | 135,891 → 135,535 | 3.04 / 885.3 | 4.29 / 1057.8 | 6.92 / 1050.2 | 8,830,239  |
| LLM JSON | 9,750 → 10,000  | 13,750 → 14,750   | 0.98 / 123.7 | 0.79 / 192.0  | 1.94 / 202.5  | 2,485,223  |

- HP · [2026-09-01](https://github.com/obophenotype/human-phenotype-ontology/releases/download/v2026-09-01/hp.obo) → [2026-12-09](https://github.com/obophenotype/human-phenotype-ontology/releases/download/v2026-12-09/hp.obo)
- MONDO · [2026-11-03](https://github.com/monarch-initiative/mondo/releases/download/v2026-11-03/mondo.obo) → [2026-12-01](https://github.com/monarch-initiative/mondo/releases/download/v2026-12-01/mondo.obo)
- LLM JSON is synthetic. Make 250 copies of each side of `examples/datasets/llm-extraction`. Prefix node ids, labels and edge endpoints with the copy number (`0:` through `249:`), concatenate the node and edge arrays and omit meta.

Both ontologies use consecutive releases. Both MONDO files warn about multiple names for `GO:0051705` and were measured as published. Place the files in the directory below and set `before` and `after` to the corresponding filenames. On macOS, `maximum resident set size` is in bytes.

```sh
cargo build --release -p kgdiff
bin="$PWD/target/release/kgdiff"
cd /tmp/kgdiff-bench
/usr/bin/time -l "$bin" "$before" "$after" --stat >result
/usr/bin/time -l "$bin" "$before" "$after" --json - >result
/usr/bin/time -l "$bin" "$before" "$after" -o /tmp/kgdiff-bench/report.html >result
wc -c report.html
```

## Why is a change reported as a merge or a move rather than as removed and added?

Because kgdiff matched the nodes across versions and classified what happened to them. If it
paired nodes you consider different, use `--match id` to pair by id only, raise `--threshold`,
or turn off merge and split detection with `--no-merges` and `--no-splits`.

## Why didn't kgdiff pair two nodes I consider the same?

Their similarity was below the threshold (0.82 by default), or another candidate was about as
likely. Such near misses are listed as possible matches: at the end of the terminal summary and
of the Markdown summary (so in pull request comments too), and in the viewer's detail panel.
Lower `--threshold`, add the old name as a synonym, or state the pairing explicitly with a
replacement link (`replaced_by` in OBO, `IAO:0100001` in RDF, `replacedBy` in kgdiff JSON).
[How kgdiff tells changes apart](./guide/matching.md) walks through examples, and [Graphs
without stable ids](./guide/llm-graphs.md) explains the scoring.

## Is the output deterministic?

Yes. The same inputs and options give byte-identical diffs, deltas and layouts. HTML reports
include a timestamp unless you pass `--reproducible`.

## Can kgdiff diff OWL axioms?

kgdiff diffs the graph an ontology describes, existential restrictions included, but it does not
reason, and other class expressions appear as anonymous nodes. For axiom-level review, use a tool
such as `robot diff` alongside it. See [Ontologies](./guide/ontologies.md#limits).

## How do I ignore attributes that always change?

`--ignore-attr <key>`, repeated for each key. Ignored attributes are still shown in the details
but never count as changes. The delta still carries them, so applying it gives exactly the new
version ([Delta format](delta-format.md#ignored-attributes)).

## Which languages does kgdiff speak?

English and Chinese: `--locale zh-CN` for the CLI and the reports, the `locale` attribute for the
viewer. By default the CLI follows `LANG` and the viewer the browser's language.

## How does kgdiff compare with other tools?

Text diffs compare serializations; ontology tools such as ROBOT diff list changed axioms as text.
kgdiff matches nodes, names the changes (merges, splits, moves, renames) and shows both versions
on one stable map for review. The [comparison on the home page](/#compare) goes into more detail.

## Can kgdiff show a single graph?

No. kgdiff always compares two versions, and its colors mean change, so a graph on its own would
be drawn all in gray. To explore one graph, use a graph visualization library: [Browse a graph
with G6](./guide/g6.md) reads any file kgdiff reads and draws it with AntV G6. While you review a
diff, the viewer already lets you look around: search the whole graph with `/`, click an
unchanged node to see its details, and widen the context in Changes only.

## What does kgdiff need?

Node.js 22 or later for the CLI and the libraries in Node, and an evergreen browser for the
viewer.
