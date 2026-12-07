---
"@kgdiff/cli": patch
---

On Windows, `NUL` is an output like `/dev/null` on Unix (`-o NUL`, `--json NUL`, `kgdiff apply --verify-target -o NUL`). It failed with `Unexpected error: Incorrect function.`: Windows gives no metadata for a device, so the check that an output is not an input stopped there. A device or a pipe is now written in place, and it is never taken for an input.
