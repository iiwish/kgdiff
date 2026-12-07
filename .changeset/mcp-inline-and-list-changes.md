---
"@kgdiff/cli": patch
---

`kgdiff mcp` (experimental, #13) has a third tool and takes graphs as text. `list_changes` returns the `hunks` of `kgdiff --json` a page at a time (`offset`, and `limit`, default 50, at most 200; the result has `total` and `next_offset`), each with its `title`, `subtitle` and `changes`, the delta ops it points to, for a change too large for the Markdown of `diff_graphs`. Every tool takes a side as text in `before_text` or `after_text` instead of a path, with a format in `format` or in the new `before_format` / `after_format`; the text is not written to disk, and messages call it by its argument. Calls that worked before return what they returned.
