---
"@kgdiff/core": minor
"@kgdiff/compute": minor
"@kgdiff/scene": minor
"@kgdiff/cli": minor
---

GraphML, GEXF and JSON preserve undirected edges with ordered endpoints. The viewer omits their arrows. GEXF mutual edges retain their direction marker. NetworkX multigraph keys are dropped with a warning. Regenerate 0.12 deltas for affected graphs because strict application checks the base hash.
