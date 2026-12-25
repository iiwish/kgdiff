---
"@kgdiff/cli": minor
---

Rust hosts implementing the experimental `CliIo` interface now use `&Path` and `PathBuf` for paths, `usize` for terminal width and `SystemTime` for the clock. `FileStat::modified` exposes the last modification time when available.
