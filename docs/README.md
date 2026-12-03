# Phero Lang documentation

Phero Lang is a multi-surface modeling language: every surface follows the same
pipeline (`check` → `ir` → backends) and compiles to its own versioned JSON
artifact. This index routes to the right document.

## The language

| Document | Surface | What it covers |
|---|---|---|
| [LANGUAGE.md](LANGUAGE.md) | `.mox` / `.actor` | The normative reference: the structural domain model (packages, classes, features, operations, enums, datatypes, vocabularies), the `.actor` authorization dimension, `import schema`/`import rune`, canonical instance JSON, tooling |
| [EXPRESSIONS.md](EXPRESSIONS.md) | all surfaces | The expression language: grammar, type system, and the numbered semantic rules (R1–R9, A1–A6, U1, L1/L2) that diagnostics cite |
| [DDD.md](DDD.md) | `.ddd` | Sculptor-style designs: applications, modules, services, repositories, searches, entity state machines (lowered to xstate-ir) |
| [EVENTS.md](EVENTS.md) | `.evt` | Event contracts: versioned events, channels, subscriptions |
| [DEPLOY.md](DEPLOY.md) | `.deploy` | Deployment projections: components, profiles, targets, policies |
| [USECASES.md](USECASES.md) | `.uc` | SysML v2 use case patterns: subjects, actors, messages, successions, `realizes` |
| [CMMN.md](CMMN.md) | `.cmmn` | CMMN 1.1 case management: cases, case files, plans, sentry criteria — and the cmmn-rs seam |
| [DMN.md](DMN.md) | `.dmn` | DMN 1.6-style decision models: the decision-requirements graph, external markdown decision tables, decision services — and the `.ddd` decision link |
| [RUNE.md](RUNE.md) | `.rosetta` | The FINOS Rune DSL in tree: the toolchain, the versioned `RuneModel` artifact, scoping, diagnostics, the Java oracle and the CDM conformance gates |
| [IFML.md](IFML.md) | `.ifml` | Interaction flows: views, components, events, the reference pattern library |
| [VERSIONING.md](VERSIONING.md) | all | The versioning/release policy: what 0.x promises, what 1.0 freezes, what a release consists of, and the one allowed pre-1.0 wire break |
| [NAMING.md](NAMING.md) | all | The normative spelling contract: product name, wordmark, binary, crate names, env vars, wire keys — every other document links here instead of restating a rule |

## For consumers and contributors

| Document | Read it when… |
|---|---|
| [../README.md](../README.md) | you want the overview: what Phero Lang is, status, CLI usage, integration styles |
| [INSTALL.md](INSTALL.md) | you are installing the toolchain — the one normative install page: released binary + checksums, `cargo install --git`, upgrade, uninstall, and `--version` provenance |
| [EDITORS.md](EDITORS.md) | you are wiring an editor to `pherolang lsp` — what the stdio server provides, and the Neovim / VS Code / Zed setups (untested ones marked) |
| [../examples/README.md](../examples/README.md) | you learn from working code — the canonical examples compile one domain through every surface, CI-enforced |
| [BACKENDS.md](BACKENDS.md) | you write a backend (in or out of tree) that consumes Phero Lang artifacts |
| [CEDAR.md](CEDAR.md) | you enforce `.actor` policies or `.cmmn` cases with Cedar: the type mapping, session kinds, `never_both` forbids, the `Cases` verb layer, and the request context a host must supply |
| [GOLDENS.md](GOLDENS.md) | you changed an emitter, a fixture, or a version number — what a golden is, the one regeneration command, the writer inventory, and the byte-shape rules |
| [GRAPH.md](GRAPH.md) | you want one queryable artifact spanning every surface — the semantic graph's node/edge vocabulary, its import-connected applications, `pherolang graph build`, the artifact-only `graph query` surface and cross-policy analytics, and the node table the editor shares with it (the union integrity pass, the navigation span tables, the LSP contract) |
| [HIGHLIGHTING.md](HIGHLIGHTING.md) | you consume compiler-backed highlighting — the class/modifier taxonomy, the nine-surface registry, span and engine guarantees, the `pherolang highlight` JSON/HTML contract, and the CSS seam the sites and editors build on |
| [RUNE-BODIES.md](RUNE-BODIES.md) | you care about executing imported Rune (`.rosetta`) logic — the design RFC for lowering Rune bodies |
| [SEMANTICS.md](SEMANTICS.md) | you want the claim ladder: what the program claims, the per-surface judgments, theorem S and its assumptions, and the explicit non-goals with their reversal triggers |
| [VERIFICATION.md](VERIFICATION.md) | you need the proof-obligation register: every claim, its status (`proved`/`tested`/`argued`/`assumed`), its evidence pointer and review date — generated from `docs/verification/register.json`, gated by CI |
| [../AGENTS.md](../AGENTS.md) | you change the compiler itself: crate ownership, commands, testing quirks, gotchas |
| [REBRAND.md](REBRAND.md) | you are migrating a 0.2 consumer — the old → new command, env-var, crate, path and wire tables, and the operator checklist that is not a repository diff |
| [RELEASE-0.3.0.md](RELEASE-0.3.0.md) | you are cutting the 0.3.0 release: the gate, the repository rename, the tag, and the install smoke test |
| [RELEASE-0.4.0.md](RELEASE-0.4.0.md) | you are cutting the 0.4.0 release: the highlight/grammar contract, the tag, and the post-publish site regeneration |
| [RELEASE-0.5.0.md](RELEASE-0.5.0.md) | you are cutting the 0.5.0 release: the tag, the Studio worker asset, and the post-publish site regeneration and rebuild |
| [adr/](adr/README.md) | you are asking *why* — the architecture decision records, starting with the rename itself |

## Reading paths

- **"I am new to Phero Lang"** → the [Guide](guide/mox/overview.md): language
  overviews, tutorials, how-tos, and reference written for people using the
  languages rather than changing them.
- **"I want to model a domain"** → the [domain models
  guide](guide/mox/overview.md), then the `.mox` examples in
  [../examples/](../examples/).
- **"I want to design the application"** → the [application design
  guide](guide/ddd/overview.md): services, entities and repositories,
  lifecycles, values, and DTOs. Contracts follow with
  [EVENTS.md](EVENTS.md).
- **"I want to design the interaction"** → the [interaction flows
  guide](guide/ifml/overview.md): views, navigation, data bindings, and
  authorization.
- **"I want to model the business rules"** → the [decision models
  guide](guide/dmn/overview.md): typed inputs, decision tables, and decision
  services.
- **"I want to define events and contracts"** → the [event contracts
  guide](guide/evt/overview.md): versioned events, channels, and subscriptions.
- **"I want to coordinate adaptive work"** → the [case management
  guide](guide/cmmn/overview.md): cases, stages, tasks, and milestones.
- **"I want to deploy the application"** → the [deployment models
  guide](guide/deploy/overview.md): architecture, profiles, and deployments.
- **"I want to describe use cases"** → the [use case patterns
  guide](guide/uc/overview.md): subjects, actors, and successions.
- **"I want traceable requirements"** → the [intent specifications
  guide](guide/intent/overview.md): stable ids, links, and the coverage pass.
- **"I want to generate a system"** → the support-desk stack in
  [../examples/](../examples/) walks domain → policy → design → events →
  use cases → flows → deployment → case; the README's walkthrough compiles
  each layer by hand.
- **"I want to consume Phero Lang from my tool"** → [BACKENDS.md](BACKENDS.md)
  (artifact contract), or the root README's integration styles.
- **"I want evidence, not assurances"** → [SEMANTICS.md](SEMANTICS.md) for
  what is claimed and refused, [VERIFICATION.md](VERIFICATION.md) for each
  row's status, evidence pointer and review date, and [RECEIPTS.md](RECEIPTS.md)
  for checking a release's evidence without the prover toolchain.
- **"I want to add a surface"** → [../AGENTS.md](../AGENTS.md) (the table
  row), then any per-surface doc as the template.
