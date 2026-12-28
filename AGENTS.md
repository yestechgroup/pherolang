# AGENTS.md

Rust cargo workspace. `.mox` modeling sources compile to a Core IR artifact; backends (Rust codegen, JSON Schema) consume only that IR. Language reference: `docs/LANGUAGE.md`; expression spec: `docs/EXPRESSIONS.md`; every other document: `docs/README.md`.

## What belongs in this file

Invariants, traps, and commands: what an agent must know before touching the compiler. **Never normative tables or field-by-field contracts** — the grammar lives once in the parser module docs and the wire/editor contracts live in `docs/`, each bullet linking its owner. State the consequence here; let the doc state the rule. A bullet that needs more than about three sentences belongs in its owning doc, and a surface's row below stays one line per cell.

## Pipeline (crate ownership)

Surfaces are parsed in `phero-syntax` (logos lexer + chumsky parser), resolved/validated/lowered in `phero-driver` (salsa-based), and land as versioned `phero-ir` artifacts that the backends and downstream consumers ingest. The **normative grammar (EBNF) per surface lives exactly once**, in the parser module docs: `crates/phero-syntax/src/parser/mod.rs` for the `.mox` family, `crates/phero-ifml/src/parser/mod.rs` for `.ifml`, `crates/phero-syntax/src/rune/mod.rs` for `.rosetta`. Docs link to it instead of restating it. A new surface is a table row, not an appended sentence.

| Surface | Parse / fmt (`phero-syntax`) | Compile (`phero-driver`) → artifact (`phero-ir`) | Consumers in tree | Docs |
|---|---|---|---|---|
| `.mox` domain model | `parse` / `format` | `compile_str`, `compile_files` → **Core IR `Model`** | rust, jsonschema, cedar | `docs/LANGUAGE.md` |
| `.actor` actor policy | `parse_actors` / `format_actors` | `compile_actors_str` → `ActorModel` | cedar (beside the `Model`) | `docs/LANGUAGE.md` (actor section), `docs/CEDAR.md` |
| `.ddd` design | `parse_ddd` / `format_ddd` | `compile_ddd_str`, `compile_ddd_app_str` (root plus fragments) → `ddd::DddModel` | `phero-backend-ddd` (contract check); codegraph is external | `docs/DDD.md` |
| `.evt` event contract | `parse_evt` / `format_evt` | `compile_evt_str` → `events::EventModel` | none | `docs/EVENTS.md` |
| `.deploy` deployment model | `parse_deploy` / `format_deploy` | `compile_deploy_str` → `deploy::DeployModel` | none | `docs/DEPLOY.md` |
| `.uc` use case pattern | `parse_usecases` / `format_usecases` | `compile_usecase_str` → `usecases::UseCaseModel` | none | `docs/USECASES.md` |
| `.intent` intent specification | `parse_intents` / `format_intents` | `compile_intent_str` → `intents::IntentModel` (plus an unserialized span table) | none | `docs/INTENTS.md` |
| `.cmmn` case management | `parse_cmmn` / `format_cmmn` | `compile_cmmn_str` → `cmmn::CmmnModel` | cmmn (cmmn-rs JSON), cedar (`Cases` verbs) | `docs/CMMN.md` |
| `.dmn` decision model | `parse_dmn` / `format_dmn` | `compile_dmn_str` → `dmn::DmnModel` | dmn (dsntk engine model) | `docs/DMN.md` |
| `.ifml` interaction flow, CLI commands | in `phero-ifml`: `parse_ifml` / `format_ifml` | in `phero-ifml`: `compile_ifml_str` → `ifml::IfmlModel`; `manifest_ifml` → `ifml_manifest::IfmlManifest` | none | `docs/IFML.md` |
| `.rosetta` (Rune DSL) | `rune::parse_rune` / `format_rune`, own lexer ([ADR 0013](docs/adr/0013-rune-keeps-its-own-token-enum.md)); model and resolver in `phero-rune-model` / `phero-rune-resolve` | `rune::compile_rune` → `rune::RuneModel`; also lowered into `.mox` by `import rune` (contract: `crates/phero-driver/src/rune/` module docs) | none | `docs/RUNE.md` |

What each surface may import:

- Raw `.mox` domains only: `.actor`, `.evt`, `.intent`. A `.dmn` adds compiled `.evt`; it never depends on DDD.
- `.uc` takes domains plus compiled `.ddd`/`.actor`/`.evt`; `.cmmn` takes the same plus `.dmn`; `.deploy` takes compiled `.ddd`/`.ifml`/`.evt` (`gather_deploy_imports`).
- `.ddd` validates against actor policies and decision models only when the host's `CompileInputs` provides them; absent ones are not an error.

Rules that hold across surfaces:

- Backends must consume **only** `phero_ir` artifacts — never the AST. Lowering happens in `phero-driver`.
- **One surface table, one compile pipeline**: the surface identity lives once in `phero_parser::Surface` (`crates/phero-parser/src/surface.rs`), re-exported as `phero_driver::SurfaceKind` and `phero_highlight::Surface`. `commands/pipeline.rs::compile_one` is the CLI's one per-surface dispatch (exhaustive, no `_` arm). A new surface is one enum edit plus the per-surface rows of each host — never a second enum or a new `is_*_file` tower. Contract: [docs/GRAPH.md](docs/GRAPH.md#one-surface-table-one-compile-pipeline).
- The serialized IR is a versioned wire format: camelCase, adjacent tagging, `formatVersion` gate; rules live in the `phero-ir` crate docs. New fields must be `#[serde(default)]` (+ `skip_serializing_if`) so models that do not use them stay **byte-identical** — golden tests enforce this.
- Core IR `Feature.id` is an **intra-publication ordinal**, not an identity: reordering renumbers it. Consumers key continuity on `(package, class name, feature name)`; a rename is a new identity (DF2 #325, register V10).
- **Domain imports**: every compile entry point takes one `DomainImports` bundle, keyed `(mox path, import path)`; `DomainImports::default()` provides nothing (→ `imported schema/rune '<path>' was not provided`). The host resolves content from disk; the driver stays filesystem-free. For `.actor`/`.ddd` compiles the bundle also carries each imported domain's own imports.

The other crates: `phero-expr` (expression parser/typechecker), `phero-vocab` (providers/lockfile), `phero-diagnostics` (the code registry), `phero-runtime` (generated code's support lib), `phero-backend-common` (canonical JSON key order, instance ids, the generated-file writer), `phero-lsp` and `phero-lsp-wasm`, `phero-highlight`, `phero-cli` (the `pherolang` binary), `phero-testkit`, `phero-verify` (Creusot-specified semantic-graph kernel; proofs run locally with `cargo creusot -p phero-verify`, not in CI), and `phero-evidence` (the register and verification receipts; pure, no filesystem or compiler access).

## Commands

```sh
scripts/ci-local.sh              # THE gate: every step must report *-OK before pushing
scripts/ci-local.sh build|rebrand|docs-lint|test|clippy|fmt|receipt|docs    # one CI step at a time
scripts/ci-local.sh audit        # supply chain: cargo deny check + cargo audit (separate CI jobs)
scripts/ci-local.sh studio       # build, budget-check and drive the Studio wasm worker (ADR 0015; never in `all`)
scripts/ci-local.sh rune-oracle  # Rune parity deep gate (JDK 21 + Maven + network; never in `all`) — run after any Rune parser/model/resolver change
scripts/mutants.sh [--list]      # apply each tested register row's mutant and run its pinned tests; needs a clean tree
scripts/dev-test.sh [args...]    # `cargo test` with the CI env — the cheap path for "just run the tests"
cargo test -p phero-driver --test navigation      # one test suite
cargo test -p phero-driver --test rune_conformance --test rune_oracle --test rune_cdm -p phero-rune-resolve    # the offline Rune suites
scripts/regen-goldens.sh         # regenerate every golden (`--check`: fail if the tree goes dirty) — docs/GOLDENS.md
PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test ddd_golden      # regenerate one suite's goldens
```

Prefix these with `cargo run -q -p phero-cli --`:

```sh
check tests/conformance/                      # project mode: every file, then the union integrity pass per application
build tests/conformance/ -o target/phero      # one artifact per file
ir <file>                                     # one artifact (`--expand` inlines `.ifml` `use` sites)
graph build examples/ -o target/examples.graph.json      # the semantic graph across surfaces
graph query <graph.json> affected-by '<node id>'         # artifact-only queries and analytics (`--fail-on-findings`)
explain E0104                                 # one diagnostic code (`--list`: every code and its band)
docs lint                                     # the documentation quality gate (docs/documentation/)
highlight <file> --format json                # compiler-backed highlighting (`--format html`)
grammar --check site/packages/highlighting    # generated editor grammar guard
verify <files...> -o <receipt.json>           # emit a receipt (`--check`: standalone; `--check-fresh`: regenerate and compare)
artifact check <artifact.json>                # validate an artifact (`--against <old>`, `--domain <domain.json>`)
```

CI (`.github/workflows/ci.yml`) **invokes `scripts/ci-local.sh` for every gate**, and a step exits non-zero on a `*-FAIL` marker, so the script is the single source of truth for the gate sequence and for `FIXTURE_FORMAT_GLOBS`: a new fixture directory is a one-file edit (issue #121). A warning anywhere is a failure. Before branching, check main's latest run is green.

## Build cache and disk

- **`mbx` (mr boxington) is the machine-wide compilation cache.** A clean `cargo test --no-run` costs ~70–80 minutes; through mbx it restores in seconds, including in a fresh worktree. `mbx setup` installs the cargo shim, so plain `cargo` and the scripts route through it. Use one mode per checkout: alternating mbx and plain cargo recompiles build-script units. `mbx cache stats` / `mbx gc --dry-run` inspect the store (`~/.cache/mbx`); `MBX_*` variables disable features (https://mr-boxington.jdx.dev/configuration).
- **Cache keys**: `rust-toolchain.toml` pins 1.100.0 — bump it in one deliberate commit, never with a silent `rustup update`. The scripts use `-C debuginfo=0` + `CARGO_INCREMENTAL=0`; a bare `cargo test` is a different key set, and mixing the two halves the hit rate.
- **The build dir is a disk budget** (issue #261): cargo **never collects old hashes** under `target/debug/build/`, and with the default `debuginfo=2` one worktree reached over 100 GB. Reclaim with `rm -rf target/debug/build/phero-*` (**workspace crates only** — never delete `target/debug/build` wholesale, it is the live cache). Decision: no `[profile.dev] debug = 0` in `Cargo.toml`; `scripts/dev-test.sh` is the cheap path.
- **`ld terminated with signal 7 [Bus error]` is resource exhaustion, not a compiler bug.** Doctest linking dies this way when the disk is full or when `TMPDIR` is a small tmpfs `/tmp`. Check `df -h` first; the scripts already point `TMPDIR` at `target/tmp` and cap the jobs.
- Watch for orphaned `cargo`/`rustc`/`rust-lld` processes after killed builds: they lock `target/`.

## Testing quirks

- **Golden fixtures** under `tests/conformance/` and `examples/artifacts/` are byte-compared, and goldens are the spec: regenerate with `PHERO_UPDATE_FIXTURES=1`, then read the diff. Changing any emitter usually invalidates several. Writers and byte-shape rules: [docs/GOLDENS.md](docs/GOLDENS.md).
- **Scratch-crate e2e** (`phero-backend-rust/tests/codegen_end_to_end.rs`) generates Rust into a *separate cargo project* under `target/scratch/` and tests it there. Deleting `target/scratch/` is always safe. The scratch crate must keep `[workspace]` (empty) to stay out of ours.
- **Adding an example means registering it**, or the harness fails. Domain examples: `examples_flow.rs` (with scratch assertions and an instance), `examples_schemas.rs`, and `phero-cli/tests/cli/`. Artifact surfaces: `crates/phero-driver/tests/examples_artifacts.rs` and `ARTIFACT_EXAMPLES` in `phero-cli/tests/cli/`. `.ifml`: `crates/phero-ifml/tests/examples.rs`. A new `*.case.json` golden joins phero-backend-cmmn's `engine` suite, which runs the real `cmmn-rs`.
- **Canonical fixture vs formatter source**: each artifact surface has canonical models under `tests/conformance/<surface>/` that the fmt gate covers, plus a deliberately **non-canonical** source under `tests/conformance/models/` that the formatter golden compares. Never cite the model copy as canonical or "fix" its spacing.
- **No network in tests**: `pherolang vocab fetch` is the only command that fetches.
- **LSP tests are in-process** via `LspService` + client socket, and assert a compile counter (`initialized_service_counted`), never timing. The client socket is a **capacity-1 channel**: interleave reads (`next_publish`/`drain_socket`) with opens or the server's publish deadlocks the handler. A changed document republishes the open documents that depend on it, so read until the request completes, not until a quiet gap.
- Property tests validate generated instances through round-trips: treat a shrinking counterexample as a real bug, not a flaky test.

## Gotchas

### Compiler-wide

- **Every diagnostic has a registered code**: build it as `Diagnostic::error(message, span).numbered(E_…)`, which leads the message with the code. A new code is a row in the central `phero-diagnostics` registry, never a local constant; shared failures use the `driver.domain` codes. The guard is `every_driver_diagnostic_is_built_with_a_code` (`crates/phero-driver/tests/diagnostic_codes.rs`).
- **An unknown-name diagnostic suggests through `with_suggestion(written, declared)`** (after the fallback `.with_help`), never a hand-formatted did-you-mean: it also records the `Rename` behind the editor's quick fix. The diagnostic's span must contain the written name once, or there is no fix.
- **Every host file read goes through `HostFs`** (ADR 0015): `DiskFs` behind the driver's default `fs` feature, `MemoryFs` for the browser worker. A new `std::fs` call in the driver or the LSP server breaks the wasm32 gate. Vocabulary snapshots are host input too (`DomainImports.vocab`).
- `phero_driver::workspace_imports` is the one host-side bridge for `import schema`/`import rune` disk resolution, shared by the CLI and the LSP; `collect_for_source` re-keys when the driver key differs from the disk path (the LSP keys documents by URI). Import-path strings must match provided paths exactly.
- `phero-parser` is the **only** crate that permits `unsafe`: chumsky's `Input` trait requires it for the shared byte-span `Tokens` input. `phero-syntax` re-exports `Span`, `ParseError`, and `Tokens`; don't copy the input impl into a surface crate. `phero-expr` deliberately uses chumsky `Stream` + `.boxed()` levels (unboxed towers overflow the 2 MB test-thread stack).
- Comments: `lex()` drops them for the parser; `lex_with_comments()` is what `fmt` uses. Parser spans are **byte offsets**.
- Salsa session pattern: `Database::new()` (Clone), `SourceFile::new(&db, path, text)`, `file.set_text(&mut db).to(...)`; tracked fns return `Clone + PartialEq` types.
- Typed expression checking for ANY surface goes through `phero_expr::DomainTypes` (`from_model`, `merge`, `insert_class`, `insert_enum`). Never synthesize a fake `phero_ir::Model` to get one.
- `docs/EXPRESSIONS.md` rules R1–R4 are test-citable contracts (overflow, null-safe equality, Option propagation, division); lowering changes must keep them aligned. A non-member string literal compared against an enum is a closed-set error (rule L3).
- `pherolang fmt` dispatches by file extension; stdin is treated as `.mox`.
- **The pre-0.3 name is gated**: `scripts/check-rebrand.sh` fails on a revived old-name token outside its allowlist, so a new occurrence is an allowlist row with its reason, never a wordlist patch. `docs/NAMING.md` is the spelling contract: the product is **"Phero Lang"** (never bare "Phero"), the binary is `pherolang`, the crates are `phero-*`.

### `.mox` and generated code

- `id`/`readonly`, `schema`/`rune`/`sigil` (only after `import`), and `to` (delegation lines) are contextual identifiers, usable as names. Actor words (`actors actor agent capability grant permit forbid when obligation on never_both delegation purpose cedar import`) ARE real keywords on every surface that shares the lexer, escapable with `^`: never use a bare `agent` as a `.ddd` parameter or `.dmn` input name.
- `import schema "<path>" as <Alias>` registers a **nominal, feature-less class**; the JSON content is validated but never lowered into features.
- **`import rune` is the spelling; `import sigil` is an alias** until 1.0 that `pherolang fmt` rewrites. Never add a new `sigil`-named public API.
- `rust` op bodies are emitted **verbatim**; an `expr` body is parsed, typed, and lowered at generate time; no body ⇒ no generated method. For Rune functions, no `"rune"` target means a `todo!()` stub, while a present-but-invalid one is a hard generate-time error. Contract: [docs/BACKENDS.md](docs/BACKENDS.md#the-serialized-artifact-contract-summary).

### `.actor` and Cedar

- `when` conditions are **fully type-checked** against the capability's class; the Cedar backend separately rejects constructs it cannot map at generate time. Multiple obligations on one grant entry serialize as ONE comma-joined annotation (Cedar rejects duplicate keys). Every emitted pair must pass `cedar-policy` strict validation in tests. Contract: [docs/CEDAR.md](docs/CEDAR.md).
- `cedar-policy` is a **dev-dependency of phero-backend-cedar only**. It enables serde_json's `preserve_order` workspace-wide, so emitters must canonicalize key order themselves (`canonical_key_order` in `phero-backend-common`) or goldens drift.
- A capability granted on a **non-root** aggregate member warns; the table is built only when designs are provided **and** every domain lowered. Rules: [docs/DDD.md](docs/DDD.md#capability-nouns-on-aggregate-members-pherolang144).
- An entry's `obligation` names resolve against the union of the actors blocks' `obligation <name>;` declarations (V14).

### `.ddd`

- **Stages take one scope**: lowering functions take `DesignScope`/`ModuleScope` (`crates/phero-driver/src/ddd/scope.rs`; `FileScope`/`CaseScope` in `cmmn.rs`), not a list of arguments. Stage order is emission order, and tests pin it.
- **A root owns `application`; a fragment is top-level `module` blocks** merged through `compile_ddd_app_str`, never its own artifact (`ir` on a fragment is an error). An import resolves relative to the file that declares it. `gather_ddd_app_imports` is the one closure gatherer for the CLI, the downstream importers, and the LSP. Contract: [docs/DDD.md](docs/DDD.md#multi-file-applications-roots-and-fragments).
- **A design owns its cases; it never imports them** ([ADR 0014](docs/adr/0014-ddd-applications-own-their-cases.md)): `import "x.cmmn"` is `E0418`, and `case "x.cmmn";` is a module member. The owning application is **first in the case's design bucket, keyed by the root path**. A harness compiling a cased design by hand must attach the companions as every host does (`DddAppImports::with_companions`, `phero_testkit::with_owned_cases`), or it gets `E0417`. A case error discards the artifact.
- `root`/`aggregate <Root>` outrank the containment derivation; an undecidable boundary warns E0385 and leaves `isAggregateRoot` absent, which the artifact check then refuses. `extend` (E0387, retired; the number is reserved) fails to parse; `children` is the only spelling.
- A `value` is strictly immutable, with no opt-out, and the rules read the application's designs: one class may be a value in one app and an entity in another. Contract: [docs/DDD.md](docs/DDD.md#value-objects).
- A `dto` lowers `dtoShape`, and its signature slots are `DddTypeRef`s. `Design.class` is absent for a standalone DTO, and an output DTO (any derived member) cannot be a parameter. Contract: [docs/DDD.md](docs/DDD.md#data-transfer-objects).
- Statement bodies are **orchestration-only** and hard compile errors (E0359/E0360), never deferred. `throws` is explicit and complete: a raise outside it is an error, never inferred, and a delegation can only widen its target's set (`E0377`). `phero_expr::stmt::check_stmt_body` owns the typing; the driver supplies the visible vocabulary. Contract: [docs/DDD.md](docs/DDD.md#the-executable-body-posture).
- Repository queries are read-only by construction. phero-expr has no `self` keyword, so the query scope binds `self` as a class-typed root; a parameter named like a feature is an error, not silent shadowing. Contract: [docs/DDD.md](docs/DDD.md#typed-repository-queries-dd9).
- Machines are closed over their enum (V13): every state must be a literal of it, and `when` conditions must type as boolean.
- `domainFingerprint` is a staleness check, not a signature: `pherolang artifact check <design.json> --domain <domain.json>` recomputes it. **`pheroVersion` is not a classifier**: `artifact check` claims an IR artifact by `packages` alone. Contract: [docs/DDD.md](docs/DDD.md#artifact-wire-format).

### `.cmmn`, `.dmn`, `.deploy`, `.intent`

- `.cmmn` plan items and case-file items share one namespace per case, and `when` conditions type-check against a synthetic case universe. The backend lowers only the FEEL-translatable subset: plan-item predicates compile but are named backend rejections (an engine gap, not an authoring error). `external_listeners` is the one naming source for host-raised listeners, so never re-derive the ids. Contract: [docs/CMMN.md](docs/CMMN.md#resolution--validation).
- `.dmn` words are all contextual except `version` and `import`; element names share one namespace per model. Decision tables are **external markdown**, provided by the host and keyed by the path as written. Vocabulary: [docs/DMN.md](docs/DMN.md#vocabulary).
- `.deploy` words are all contextual, and setting *values* accept keyword tokens. Policies are typed against a synthetic settings universe and evaluated by the driver against the effective settings.
- **`.intent` link names are never resolved at compile time**: the project-level coverage pass (`crates/phero-driver/src/coverage.rs`, `X0009`–`X0014`) resolves them in `check`'s phase 2. An id's hyphens never lex as one token, so the grammar slices the written text from the span. `IntentLinkKind` must stay in sync with the driver's slot vocabularies. An ambiguous name emits no graph edge. Rules: [docs/INTENTS.md](docs/INTENTS.md).

### `.ifml`

- Imports are keyed `(importing-file identity, import-as-written)`; hosts gather them through `phero_ifml::walk_ifml_imports` and must provide under the same identities or nested imports miss.
- `compile_ifml_str` keeps the strict Ok/Err contract; `compile_ifml_lenient` is the LSP's entry and always returns the partial compilation. References and rename match BY NAME across every open snapshot.
- `check_ifml` **silently defers** what the shared expression language cannot type — the documented generation-time contract: don't "fix" the skips into errors. Deferral list: [docs/IFML.md](docs/IFML.md#typed-bindings).
- `.actor` imports are **load-bearing**: hosts compile them for `check_ifml_with_actors`, and an empty slice skips the authorization pass entirely. The CLI hard-errors on a missing policy; the LSP degrades to no checking.
- The cross-reference, authorization, and decision passes diagnose **the entry file plus every module body it instantiates**; modules the app never `use`s stay inert, which keeps the pattern library (`patterns/ifml/`) honest. Passes: [docs/IFML.md](docs/IFML.md#interaction-references).
- The formatter is **token-based, not IR-based**, and pinned to `tests/conformance/ifml/app.ifml` and `cli.ifml`: those tests are the layout spec. Changing a layout rule means re-formatting every `.ifml` fixture, example, and pattern in the same commit.
- `pherolang ir --expand` is opt-in; the default artifact keeps `use` references. The control/route manifest is derived **post-check** and has its own format version. Contract: [docs/IFML.md](docs/IFML.md#controlroute-manifest).

### `.rosetta`

- Builtins are **referenced** in the artifact's `builtins`, never carried in `files`. The Java dumper keeps its own legacy shape, which `legacy_shape()` in `scripts/rune/oracle_compare.py` maps back onto, so a field the artifact drops fails the oracle gate. Contract: [docs/RUNE.md](docs/RUNE.md).
- The formatter is **line-preserving**: it never moves a line break.

### Graph, integrity, and the editor

- The graph is **derived post-compile, never parsed**: `phero_driver::graph::build` receives already-compiled artifacts. The kind vocabulary is **open** — a new kind is a string constant, not an enum variant. Queries and analytics run on the artifact alone and never report `unknown` as a finding. Contract: [build](docs/GRAPH.md#the-pherolang-graph-build-command), [queries](docs/GRAPH.md#queries), [analytics](docs/GRAPH.md#cross-policy-analytics).
- **The span tables and the graph share one node table**: every definition name comes from `graph::ids`, and `IndexedReference`s carry kind hints, never a binding. The anti-drift gate is `every_indexed_definition_maps_to_exactly_one_graph_node` (`crates/phero-driver/tests/navigation.rs`), with three documented exclusions. Contract: [docs/GRAPH.md](docs/GRAPH.md#span-tables).
- `check_integrity` runs in `check`'s phase 2 only, over span-less artifacts, and its pools follow the **application, not the directory**. A standalone `cedar { … }` grant serializes an empty capability name, and action→op binding is ASCII-case-insensitive. Codes: [docs/GRAPH.md](docs/GRAPH.md#union-integrity).
- **The editor is one graph snapshot**: `.mox` uses the salsa session, `.ifml` its own compile, every other surface a directory-scoped snapshot. Diagnostics are each surface's own compile, never a second one. Build positions through `self.positions(text)` / `snapshot.positions(text)`, never a bare `PositionMap::new`. An unbindable reference yields **no location, never an error**; a cross-document rename is refused. Contract: [docs/GRAPH.md](docs/GRAPH.md#the-lsp-contract).
- **Hover facts and inlay types come from artifacts, never a second inference**: facts through `phero_driver::graph::facts`, types through the `expression_types::type_of` helper (never a bare `type_of`). Every publish goes through `send_diagnostics`, never a bare `client.publish_diagnostics`.
- Build the language service with `phero_lsp::service`, never a bare `LspService::new`, and document URIs with `server::file_uri`, never `Uri::from_file_path`: on wasm32 the latter refuses every rooted path, and the worker silently falls back to its empty disk.

### Studio and the site

- **`phero-lsp-wasm` has wasm32-only dependencies** and is empty on native: its `runtime-agnostic` feature conflicts with the CLI's `runtime-tokio`. Build it only through `scripts/build-studio-wasm.sh`; the `wasm-bindgen` pin in `scripts/studio-tools.sh` must equal the version in `Cargo.lock`. The site installs the release's worker and never builds it; `site/scripts/gate/studio.mjs` drives `/studio` in Chromium (`PHERO_STUDIO_REQUIRED=1` in CI).
- **The Studio's guided scenarios are goldens**: `site/data/studio/scenarios.json` edits `examples/support` by unique `find` text, and its `expect` is generated by `crates/phero-cli/tests/cli/studio.rs`. An example edit that moves a `find` text, or a diagnostic change that moves a code, fails three suites.
- **Highlighting is compiler-backed, never a hand-listed keyword set**: the word tables live in `phero-syntax`/`phero-ifml` (`words` modules), so a new keyword is a parser-table edit plus a drift test. Contract: [docs/HIGHLIGHTING.md](docs/HIGHLIGHTING.md).
- **Highlight output is generated**: `tests/highlight/**`, `site/packages/highlighting/**`, and `site/data/highlighting/spans.json`. Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-cli --test cli highlight`, `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-highlight --test corpus`, and `node site/scripts/sync-highlight.mjs`. Editing a docs fence moves these too.
- Production is built by Cloudflare Workers Builds on every `main` push, while the GitHub `deploy` job waits for the released version to match the workspace version: after a version bump merges, the tag must follow immediately (`docs/RELEASE-0.5.0.md`).

### Evidence

- **Verification receipts are goldens too**: `examples/artifacts/support.receipt.json` embeds hashes of the register, every source in the closure, and every artifact, so *any* change to one makes it stale. The `receipt` step fails with the exact regenerate command. Classes and schema: [docs/RECEIPTS.md](docs/RECEIPTS.md).
- The proof-obligation register is **generated**: hand-edit `docs/verification/register.json`, never the tables in `docs/VERIFICATION.md`, then run `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-verify`. The drift gate (`crates/phero-verify/tests/trusted_register.rs`) fails on a dead evidence pointer, so renaming a cited function means editing its row; every `#[trusted]` needs a `trusted[]` entry, and every entry a `#[trusted]`.
- Mutant patches (`tests/mutants/*.patch`) rot when the lines around them move: refresh the context and keep the mutation.
