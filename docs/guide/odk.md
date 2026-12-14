# Review an ODK ontology

For a pull request in an [Ontology Development Kit (ODK)](https://incatools.github.io/ontology-development-kit/)
repository, **compare the edit file on both branches**. A curator changing one parent should
see the move, not a list of changes from rebuilding imported ontologies.

## Choose the comparison

- **Term edits:** compare the tracked `src/ontology/*-edit.obo` or `*-edit.owl` with the same
  path on the base branch. kgdiff reads the file itself, not the ontologies it imports.
- **Release review:** compare the same [release variant](https://oboacademy.github.io/obook/explanation/owl-format-variants/)
  across two releases. Use base for the project's own axioms, or full to include merged imports
  and inferred relationships. Compare what downstream users actually receive.
- **Changes to imports, templates or the build:** review the generated output too. The edit file
  alone may not change. Build the same target at both revisions with the same ODK version and
  run `kgdiff old/base.owl new/base.owl --match id -o release.html` on the two results.
  Comparing an edit file to a release mixes edits with the effects of the build.

## Add a pull request check

Put this in `.github/workflows/ontology-review.yml` alongside the ODK checks. It works for OBO
edit files without running the ODK build. For a single ontology you can replace the pattern in
**both** `paths` and `files` with its exact path.

```yaml
name: Ontology review

on:
  pull_request:
    paths:
      - "src/ontology/*-edit.obo"

permissions:
  contents: read
  pull-requests: write

concurrency:
  group: ontology-review-${{ github.event.pull_request.number }}
  cancel-in-progress: true

jobs:
  review:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
        with:
          fetch-depth: 2
          persist-credentials: false
      - uses: iiwish/kgdiff@v0
        with:
          files: "src/ontology/*-edit.obo"
          args: >-
            --match id
            --hierarchy is_a --hierarchy part_of
```

The default checkout includes the PR merge commit; depth 2 includes its base parent.
The action compares each matching file against that parent. Changes are for review, not a
failing check. See [Review changes in CI](ci.md) for permissions, version pins and artifacts.

- **Identity:** `--match id` pairs terms by stable ID, not by similar names. Explicit
  `replaced_by` hints still identify replacements.
- **Parents:** each `--hierarchy` supplies one predicate and together they replace the defaults.
  Keep `is_a`; include `part_of` only if that is the relation ID in the file and you want changes
  to it reported as moves.
- **Noise:** if a build rewrites a term's `creation_date`, append `--ignore-attr creation_date`
  to `args`. Keep curated dates visible. For RDF literals, use the attribute key shown in the
  report, for example `--ignore-attr dcterms:date`. OBO header `data-version` and an ontology's
  `owl:versionIRI` are version metadata, not term attributes to suppress.

## If the edit file is OWL

For RDF/XML, change both patterns to `src/ontology/*-edit.owl` and use
`args: --match id` to keep the default hierarchy, including `rdfs:subClassOf`. The extension alone does not tell you the
serialization. If the file starts with `Prefix(` or `Ontology(`, it uses OWL Functional Syntax.
[Convert with ROBOT](https://robot.obolibrary.org/convert.html) in **both** checkouts,
using each revision's catalog and imports, then compare the saved RDF/XML files:

```sh
robot convert --input old/src/ontology/demo-edit.owl --format owl --output old.owl
robot convert --input new/src/ontology/demo-edit.owl --format owl --output new.owl
kgdiff old.owl new.owl --match id -o review.html
```

Here `old/` and `new/` are the two checkouts. Replace `demo` with the ontology ID. Converting
only the PR copy in the action's checkout leaves the base in the original format.

## Read the review

The action updates one comment on a same-repository PR when the graph changes. Start with
**Review first** for definition edits, then open the HTML artifact to inspect the affected
terms and their neighbors. For a PR from a fork, use the job summary and artifacts instead:
the action skips the comment.

For example, running the action's comparison step locally on the `uberon-edit.obo` files
from [Uberon PR #3794](https://github.com/obophenotype/uberon/pull/3794) (merge commit
`41ac39f` against its first parent `2719f06`) with kgdiff 0.12.7 and the options above
gave **11 changes in 3 hunks**. Two hunks describe edits to existing terms. The third groups
two new terms with seven relations. The log also reports undeclared endpoints on both sides:
check whether those IDs come from imports before treating them as missing terms.

The screenshot below shows a [real comment on kgdiff PR #199](https://github.com/iiwish/kgdiff/pull/199#issuecomment-7667762781)
using the [OBO example](../../examples/datasets/ontology-release), not the Uberon run.

![GitHub Actions comment showing 58 changes in 22 hunks and nine flagged for definition review](../images/odk-pr-comment.png)

The first merge groups two obsolete terms under their replacement. Check that the
replacement and the relationships carried over are what the curator intended.

## Keep ROBOT alongside kgdiff

Use [ROBOT diff](https://robot.obolibrary.org/diff.html) for the exact axioms added or removed,
especially changes to complex class expressions. Run it on the same files as kgdiff:

```sh
robot diff --left old.owl --right new.owl --output axioms.txt
```

For example, if the parent of Pie changes from Menu item to Dessert, ROBOT lists one
removed `SubClassOf` axiom and one added axiom. kgdiff groups both into one move and
names the old and new parents. A clean graph diff does not prove logical equivalence.
Keep the ODK reasoning and quality checks; see [Ontologies: OBO and OWL](ontologies.md)
for the mapping and its limits.
