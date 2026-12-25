---
"@kgdiff/cli": minor
"@kgdiff/core": minor
"@kgdiff/compute": minor
---

Graph v1 writers record `edgeIdentity: "id"` so parallel edges survive a default diff. Conflicting declarations require an explicit identity. Validators should use the updated v1 schema.
