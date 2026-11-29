# ADR 0014: A `.ddd` application owns its `.cmmn` cases

* Issue: [#425](https://github.com/yestechgroup/pherolang/issues/425) (CM1; epic [#424](https://github.com/yestechgroup/pherolang/issues/424) — case management as a first-class citizen)
* Status: accepted
* Related: [#297](https://github.com/yestechgroup/pherolang/issues/297) (D1 — codegraph consumes the design artifact), [#305](https://github.com/yestechgroup/pherolang/issues/305) (DD8 roots and fragments), [#298](https://github.com/yestechgroup/pherolang/issues/298) (DD1 resolved companions), [#432](https://github.com/yestechgroup/pherolang/issues/432) (CM8 — the engine gate)

## Context

Under D1 the downstream consumer (codegraph) reads one artifact per
application: the `.ddd` `DddModel`. Cases never reach it. The only edge
between the two surfaces runs the other way — a `.cmmn` service task names a
design operation through `execute <alias>.Service.op`, with the design
imported under that alias — so the design artifact carries nothing about the
work coordinated around its aggregates, and `.deploy → .ddd → .cmmn` does not
exist.

Adding a `.cmmn` import bucket to `.ddd` would close the gap the naive way and
create an **import cycle**: the case already imports the design.

Two shapes were on the table:

| Criterion | (a) The design owns its cases (chosen) | (b) The design names cases by link |
|---|---|---|
| Cycle | Broken by construction: the case compiles *inside* the design, so its import of the design binds the application being compiled — nothing is recompiled. | Avoided: no import, a post-hoc pooling pass. |
| Resolved companions | Every reference a consumer acts on resolves at compile time against the same application and lands in the artifact. | The design artifact would carry **unresolved names** — against the "resolved companion for every reference a consumer acts on" rule (DD1). |
| Hosts | One closure: the case files are gathered with the root, like fragments (DD8). | A second, application-level pass every host has to replicate (the `.intent` posture). |
| Standalone `.cmmn` | Keeps working unchanged for its existing contract. | Keeps working. |

## Decision

A design **module** owns cases through a `case "<path>";` member. The path
resolves relative to the file that declares the member (a root or a fragment
— the DD8 import rule). `compile_ddd_str` / `compile_ddd_app_str` compile each
owned case file through the ordinary `.cmmn` engine, with the bundle's raw
case sources (`CompileInputs::with_cases`) and with the **owning application
first in the case's design bucket**, keyed by the root path. The case's own
`import "<root>.ddd" as <alias>` therefore binds the alias to the application
under compilation; the same `.cmmn` source compiles standalone against the
pre-compiled design exactly as before.

Consequences, deliberately:

- **Cases land under their module.** The artifact gains a sparse
  `modules[].cases[]`, each an `OwnedCase` — the `source` member path as
  written plus the case-artifact `CaseDef` shape. A case-less design is
  byte-identical (`#[serde(default)]` + `skip_serializing_if`), so every
  existing golden is untouched. A `.deploy` component binding a module reads
  directly whether it hosts cases (CM5).
- **Resolved companions, in both modes.** The `.cmmn` lowering fills
  `executeRef` (the operation's `<Application>.<module>.<Service>` identity),
  `invokesRef` (the shared `DecisionRef`: contract and resolved version),
  `actorRef` (the declaring actor block), and a case-file item's `design`
  (module, stereotype, aggregate boundary) wherever the reference joins a
  supplied artifact. They are sparse, so a case compiled without its imports
  serializes as before; the standalone `.cmmn` goldens grow only by the
  companion lines.
- **An import of a case file is refused** (`E0418`): it is the cycle this
  decision rules out. A member naming an unprovided file is `E0417` at the
  member.
- **An owned case is judged against the design it lives in.** The design
  compiles first; a design error blocks the artifact before the cases run,
  and any case error discards the artifact like any design error. Case
  diagnostics carry the case file's path.
- **The fingerprint does not change.** `domainFingerprint` covers the domain
  shape the application resolved against; the cases ride inside the design
  artifact and are covered by whatever hashes the artifact itself.
- **The contract is re-checked from the artifact alone.**
  `phero-backend-ddd`'s `check_contract` requires every owned service task to
  carry its `executeRef`, naming an operation of this very artifact, and
  closes role, plan-item, case-file, and design references inside it.
- **`phero-backend-cmmn` is the reference lowering.** It turns a
  `CaseDef` into the cmmn-rs `CaseDefinition`, byte-pinned by goldens and —
  since CM8 (#432) — deserialized and driven by the real engine in CI. A
  consumer of the design artifact may reuse it over the owned cases instead
  of writing a second lowering.

## Alternatives not taken

- **(b) a non-import link.** Rejected for the unresolved-names reason above;
  it is the right shape for `.intent`, whose links are claims to verify, not
  references to act on.
- **Top-level `import "x.cmmn"`.** Rejected: the owning module would have to
  be inferred from the services a case executes, which is ambiguous when one
  case executes operations of several modules, and the import word would
  name the cycle.
