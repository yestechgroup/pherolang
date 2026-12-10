# ADR 0017: Diagnostics borrow miette's ideas, not the crate

* Issue: [#369](https://github.com/yestechgroup/pherolang/issues/369) (close the miette-shaped gaps in the shared record)
* Status: accepted
* Related: [0005](0005-shared-surface-kernel-layering.md) (SK2: the record and its code carrier), [docs/DIAGNOSTICS.md](../DIAGNOSTICS.md) (the generated registry)

## Context

The diagnostics stack is one shared record (`phero_diagnostics::Diagnostic<C>`),
the central code registry that generates `docs/DIAGNOSTICS.md`, colorless
ariadne rendering for deterministic goldens, the CLI's grouped reporter, the
LSP conversion, and `pherolang explain`. An evaluation of
[miette](https://github.com/zkat/miette) found four gaps in the record:
one span per diagnostic, two severity classes, no per-code documentation
link, and no related diagnostics. It also found that the crate itself is a
poor fit:

- **Layer mismatch.** miette is an application-error protocol: one `Report`
  leaves `main` through `?`, and its trait extends `std::error::Error`.
  Compiler diagnostics here are collected in bulk beside partial results,
  published to the editor, rendered grouped, and embedded in receipts.
- **The registry already does code metadata better.** miette scatters codes
  and URLs across derive attributes. The registry is normative, ledgered,
  generated, and byte-pinned.
- **The renderer swap is lateral or worse.** ariadne already renders several
  labels and cross-file reports, and `with_color(false)` is deterministic.
  miette's handler reads terminal width and color heuristics from the
  environment.
- **Dependency cost.** `phero-diagnostics` has two dependencies. miette's
  `fancy` feature pulls a dependency web through the supply-chain gates.

## Decision

Phero Lang does not adopt miette. The record takes three of its ideas
directly:

1. **Secondary labels.** `Diagnostic::labels` carries extra spans in the
   same source, each with its own text. `span` and `message` stay the
   primary locus and the sort key. The renderer adds one ariadne label per
   entry. The LSP publishes them as same-document `relatedInformation`.
2. **A `Hint` severity.** `Severity::Hint` is miette's `Advice` tier. It
   never blocks compilation, renders as ariadne `Advice`, and publishes as
   LSP `Hint`. No existing code changes class with this decision: moving a
   lint code to `Hint` is a per-code registry edit.
3. **A documentation link per code.** `Entry::docs_url` is derived from the
   code by convention: the base URL of `docs/DIAGNOSTICS.md` plus the
   lowercased code as an anchor. It is not a per-entry field. The generated
   page writes the anchor into each row, `pherolang explain` prints the
   link, and the LSP sets `codeDescription.href`.

The fourth gap, **cross-file related diagnostics**, is deferred. A related
entry in another file needs a path, and ADR 0005 keeps the file outside the
record. That is a scoped exception to design on purpose, not a field to add
in passing.

If terminal color is ever wanted, flip ariadne's `with_color` behind a
`NO_COLOR` check. That needs no renderer swap.

## Consequences

- A diagnostic can say "declared here" without a second diagnostic. The
  shared duplicate-declaration helper and the actor and capability
  duplicate checks carry the first declaration as a label.
- Labels cannot point into another file. Same-document locations are bound
  to the published URI at the one LSP publish point, `send_diagnostics`.
- The Rune wire format keeps two severity classes. Rune resolution emits no
  hint, and a hint would serialize as a warning there rather than change
  the artifact.
- The documentation link changes only when `DOCS_BASE_URL` changes. Moving
  the page to the site is a one-constant edit.
