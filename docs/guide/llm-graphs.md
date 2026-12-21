# Graphs without stable ids

LLM extraction pipelines, GraphRAG and the like, usually mint new ids on every run. Diffing two
runs by id then reports every node as removed and re-added, which tells you nothing.

The [llm-extraction example](../../examples/datasets/llm-extraction) holds two runs of an extractor
over the same article. Compare the three matching strategies on it:

| `--match`        | Result                 | Why                                                           |
| ---------------- | ---------------------- | ------------------------------------------------------------- |
| `id`             | 193 changes in 2 hunks | No id is shared: every node removed, every node added         |
| `auto` (default) | 58 changes in 42 hunks | Nodes pair up by similarity, but each pair reports its new id |
| `similarity`     | 45 changes in 30 hunks | Ids are ignored: what remains is what the runs disagree on    |

So when ids carry no meaning, match by similarity:

```sh
kgdiff run-a.json run-b.json --match similarity
```

With `--match auto`, the CLI suggests `--match similarity` on stderr when at least 10 node pairs match, none by equal id, and at least 80% have a `rekey` facet. Ignore ids only if they are generated per run and carry no meaning. The strategy stays unchanged. Use `-q` to silence the hint.

```
kgdiff  curie-extraction run-a → run-b                     39 → 40 nodes · 55 → 59 edges

  +3 added   −2 removed   ~24 modified   ⇄1 restructured          45 changes in 30 hunks
  +++++++++−−−−−~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~⇄

  Removed 2
  − Removed “Albert Einstein” and 1 relation               removed · type Person · was…
  − Removed “pitchblende” and 2 relations                  removed · type Mineral · was…
  Restructured 1
  ⇄ Removed “Pierre Curie” —discovered→ “Thorium”          structure · relation removed
  Modified 24
  ~ Renamed “Marie Curie” → “Marie Skłodowska-Curie”       content · ~1 attribute · +2…
  ~ Renamed “polonium (Po)” → “Polonium”                   content
  ~ Renamed “uranic rays” → “Becquerel rays”               content · +2 synonyms
  …
  Added 3
  + Added “uraninite (pitchblende)” and 2 relations        added · type Mineral · linke…
  + Added “French Academy of Sciences” and 2 relations     added · type Organization ·…
  + Added “Gustave Bémont” and 2 relations                 added · type Person · linked…
```

“Albert Einstein” is a hallucination the second run dropped; the renames are spellings of the
same entities; “French Academy of Sciences” and “Gustave Bémont” are entities only the second run
found.

## How similarity matching works

kgdiff compares each unmatched node with likely candidates in the other version. The score
weighs the labels most (aliases count too), then the neighbourhood (how many of the node's
already matched neighbours agree), then types and attributes. A pair matches when it scores at
least the threshold and clearly beats every rival; [Algorithms](../algorithms.md) gives the
exact procedure.

- **`--threshold <n>`** (default 0.82): lower it to pair more variants, at the risk of pairing
  different entities; raise it to pair only near-identical labels.
- **Near misses become suggestions.** A pair below the threshold but above 0.6, or one that ties
  with a rival, is not matched. The terminal summary and the Markdown summary list it under
  _Possible matches_, and the viewer in the node's detail panel. Above, “pitchblende” and
  “uraninite (pitchblende)” are such a pair:

  ```
    Possible matches 1
    ≈ “pitchblende” → “uraninite (pitchblende)”   72% · below the 82% threshold · name 69% · neighbours 55%
  ```

  [How kgdiff tells changes apart](./matching.md) has more examples.
- **Edges are identified by structure**, that is by source, predicate and target
  (`--edge-identity structure`, the default), so random edge ids do not matter. Use
  `--edge-identity id` when edge ids are meaningful.

## Volatile attributes

Extractors often attach values that change on every run: confidence scores, chunk ids,
timestamps. Ignore them so that they do not show up as changes:

```sh
kgdiff run-a.json run-b.json --match similarity --ignore-attr confidence --ignore-attr chunk_id
```

## Property graph formats

kgdiff reads the JSON most graph libraries export: kgdiff's own format, d3 and NetworkX
node-link data, Cytoscape.js, AntV G6 v5, graphology and vis-network. [Formats](../formats.md)
lists the fields it maps. It also reads GraphML and GEXF, so the file a tool already keeps
(LightRAG's `graph_chunk_entity_relation.graphml`, a Gephi export) needs no conversion. From
Python with NetworkX, JSON keeps the most:

```python
import json

import networkx as nx

with open("run-a.json", "w") as f:
    json.dump(nx.node_link_data(graph), f)
```

## Microsoft GraphRAG

[GraphRAG](https://github.com/microsoft/graphrag) writes its graph as Parquet tables:
`output/entities.parquet` and `output/relationships.parquet` (`create_final_entities.parquet`
and `create_final_relationships.parquet` before GraphRAG 2.0). This script turns one run into
kgdiff JSON with pandas (and pyarrow to read Parquet). The node id is the entity title, because
GraphRAG's `id` and `human_readable_id` are new on every run, while titles are unique within a
run and are what relationships use to name their endpoints. A relationship whose endpoint has no
entity is reported on stderr and left out.

```python
import json
import sys

import pandas as pd

NODE_ATTRS = ["description", "text_unit_ids", "frequency", "degree"]
EDGE_ATTRS = ["description", "weight", "combined_degree", "text_unit_ids"]


def attrs(row, columns):
    out = {}
    for column in columns:
        value = row.get(column)
        if hasattr(value, "tolist"):  # numpy arrays and numbers from Parquet
            value = value.tolist()
        if value is not None and value == value:  # skip missing values and NaN
            out[column] = value
    return out


output_dir, out_path = sys.argv[1], sys.argv[2]
entities = pd.read_parquet(f"{output_dir}/entities.parquet").to_dict("records")
relationships = pd.read_parquet(f"{output_dir}/relationships.parquet").to_dict("records")

# Relationships name their endpoints by title, and titles are unique within a run.
titles = {e["title"] for e in entities}
nodes = []
for e in entities:
    node = {"id": e["title"], "label": e["title"], "attrs": attrs(e, NODE_ATTRS)}
    if isinstance(e["type"], str) and e["type"]:  # an entity may have no type
        node["type"] = e["type"]
    nodes.append(node)
edges = []
for r in relationships:
    missing = [t for t in (r["source"], r["target"]) if t not in titles]
    if missing:
        print(f"skipped {r['source']} -> {r['target']}: no entity {missing}", file=sys.stderr)
        continue
    edges.append(
        {
            "source": r["source"],
            "target": r["target"],
            "predicate": "related_to",
            "attrs": attrs(r, EDGE_ATTRS),
        }
    )

graph = {
    "format": "kgdiff.graph",
    "version": 1,
    "meta": {"name": "graphrag", "version": output_dir},
    "nodes": nodes,
    "edges": edges,
}
with open(out_path, "w", encoding="utf-8") as f:
    json.dump(graph, f, ensure_ascii=False, indent=2, allow_nan=False)
```

Convert both runs, then compare them:

```sh
python graphrag_to_kgdiff.py run-a/output run-a.json
python graphrag_to_kgdiff.py run-b/output run-b.json
kgdiff run-a.json run-b.json --match similarity \
  --ignore-attr text_unit_ids --ignore-attr frequency --ignore-attr degree \
  --ignore-attr weight --ignore-attr combined_degree
```

`text_unit_ids` lists the chunks an entity or relationship was found in, and `frequency`,
`degree`, `weight` and `combined_degree` are totals over the whole run, so they change whenever
the chunking or a neighbour does. Without them, what remains are the descriptions, the types and
the structure. On two small runs made up for this page:

```
kgdiff  graphrag run-a/output → run-b/output                               6 nodes · 7 edges

  +1 added   −1 removed   ~2 modified   ⇄1 restructured                 8 changes in 5 hunks
  ++−−~~~⇄

  Removed 1
  − Removed “ALBERT EINSTEIN” and 1 relation                  removed · type PERSON · was l…
  Restructured 1
  ⇄ “PIERRE CURIE”: related to now points to “GUSTAVE BÉMO…   structure · relation retarget…
  Modified 2
  ~ Renamed “MARIE CURIE” → “MARIE SKŁODOWSKA-CURIE”          content · ~1 relation
  ~ Updated attributes of “POLONIUM”                          content · ~1 attribute
  Added 1
  + Added “GUSTAVE BÉMONT” and 1 relation                     added · type PERSON · linked…
```

Read the renames first: they are entities the two runs named differently, and a wrong pairing
shows there or under _Possible matches_. The added and removed entities and the retargeted
relationships are what the new prompt, model or input changed.

The column names are those of GraphRAG 3.3.0
([Outputs](https://microsoft.github.io/graphrag/index/outputs/)). The script was checked against
tables with that schema, not against a real GraphRAG run.
