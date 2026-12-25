---
"@kgdiff/core": minor
---

Rust callers now read `DiffResult` collections through `nodes()`, `edges()`, `hunks()`, `matches()` and `suggestions()`. These methods return read-only slices so callers cannot invalidate the lookup indexes. The JSON format is unchanged.
