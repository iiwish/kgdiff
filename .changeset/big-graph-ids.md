---
"@kgdiff/core": minor
"@kgdiff/compute": minor
"@kgdiff/cli": minor
---

JSON graph text preserves integer literals outside the JavaScript safe range as strings, including IDs, endpoints and attributes. Pass text or quoted IDs to avoid rounding in host objects. Regenerate 0.12 deltas when the base graph hash changes.
