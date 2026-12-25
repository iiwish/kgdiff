---
"@kgdiff/core": minor
"@kgdiff/compute": minor
"@kgdiff/cli": minor
---

JSON, GraphML and GEXF now read LightRAG's `entity_type` as a node type by default. It stays in `attrs` when a higher-priority field supplies the type. For vis-network, `entity_type` takes precedence over `group`.
