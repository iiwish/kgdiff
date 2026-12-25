---
"@kgdiff/cli": patch
---

The MCP server reuses the two most recent graph comparisons within a session so that paging through `list_changes` after `diff_graphs` can skip reading and comparing unchanged graphs. Cached responses retain the original warnings.
