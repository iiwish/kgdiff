---
"@kgdiff/cli": patch
---

`--kgcl` (experimental) writes a change of an OBO term's `subset` clauses as `add X to subset S` and `remove X from subset S`, where it wrote a comment, and a created term's subsets after its `create node`. OAK 0.7.5 (`runoak apply`, simpleobo) applies them; a subset KGCL cannot write as it is (empty, quoted, a URL, or twice in the list) stays a comment. The other attribute changes stay comments: KGCL has no command for xrefs, `consider` or `namespace`, and simpleobo stops at `change annotation` with a `NotImplementedError`.
