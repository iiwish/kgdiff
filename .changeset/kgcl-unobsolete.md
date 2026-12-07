---
'@kgdiff/cli': patch
---

`--kgcl` (experimental) writes a node that is no longer deprecated as a comment, where it wrote `unobsolete X`: no implementation of OAK 0.7.5 applies that command, and with simpleobo `runoak apply` stopped at it with a `NotImplementedError` and wrote nothing, so one such node lost every other change of the file. The comment holds the operation, as the other comments do. Found by applying the commands of the `ontology-release` example with OAK in both directions; the rest applied as written.
