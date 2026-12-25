---
"@kgdiff/cli": patch
---

On Windows, `--open` opens HTML reports without passing the path through the command shell. Names containing `&` or `%TEMP%` stay literal.
