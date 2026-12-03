# ADR 0015: Phero Lang Studio runs the real language service in the browser

* Issue: [#379](https://github.com/yestechgroup/pherolang/issues/379) (improve the website hover demo)
* Status: accepted
* Amends: [0002](0002-static-hover-reference-panels.md) R5 (Option B is adopted, at a new route)
* Related: [0003](0003-compiler-backed-highlighting-is-the-source-of-truth.md) (compiler-backed highlighting), [docs/GRAPH.md](../GRAPH.md#the-lsp-contract) (the LSP contract)

## Context

ADR 0002 shipped `/demo/hover` as a static reference: two excerpts, six
authored symbols, zero client JavaScript. It deferred Option B, "a Monaco or
CodeMirror editor with a browser LSP bridge", until editing, completion, or
diagnostics became requirements. Issue #379 makes them requirements: the
public demo has to show how tight Phero Lang's type safety is. A static page
can show that the compiler documents code. It cannot show the compiler
rejecting a model, because the reader cannot change the model.

The property worth demonstrating is cross-surface. One edit to
`support.mox` is diagnosed in `support.ddd`, `support.actor`, and
`support.cmmn`. The `phero-lsp` server already answers that for every
surface, so the open questions are where it runs and how the browser
reaches it.

The tree constrains the answer:

- **The compiler is almost filesystem-free.** Every `phero-driver` compile
  entry point takes source text plus a `DomainImports` or `CompileInputs`
  bundle. Disk access lives in `workspace_imports` (a host bridge) and in
  one leak: the vocabulary snapshot read in `lower/vocabulary.rs`.
- **The semantic layer already exists.** `NavigationIndex` and
  `SurfaceIndex` (`crates/phero-driver/src/navigation/`) answer
  symbol-at-offset, definition, and references from text and byte offsets.
  `GraphIndex` with `graph::query::affected_by` and `dependencies` answers
  impact questions from the graph artifact alone. No new semantic crate is
  needed.
- **`phero-lsp` is entangled with its host.** `PheroBackend` implements the
  `tower-lsp-server` trait directly, runs on a multi-threaded tokio runtime
  over stdio, and calls `std::fs` from `server/pipeline.rs`,
  `server/graph.rs`, and `server/rosetta.rs` to read imports and scan the
  document's directory.
- **The site has no runtime.** Both apps are prerendered Astro on Workers
  static assets. Introducing a server for one route adds hosting, session
  isolation, abuse handling, and cold starts to a site that has none.

## Decision

| # | Decision | Rationale |
|---|---|---|
| S1 | Build **Phero Lang Studio** at `/studio` on `phero-web`: Monaco, a file explorer over the `examples/support` application, a Problems panel, and cross-file navigation | Editing is the requirement 0002 named as the trigger for Option B. A separate route leaves `/demo/hover` intact. |
| S2 | The language service runs **in the browser**: `phero-lsp` compiled to `wasm32-unknown-unknown`, hosted in a dedicated Web Worker | The demo project is small and fixed, and the compiler takes text. A worker needs no hosting, has no session to isolate, sends no source anywhere, and works offline. |
| S3 | **One language service, two transports.** `phero-lsp` stays the only implementation; a `Vfs` trait replaces its direct `std::fs` calls, with a disk implementation for the native server and an in-memory one for the worker | A second implementation in TypeScript, or a browser-only subset, would contradict what the demo is meant to prove. Native behaviour is unchanged and the existing LSP suites guard it. |
| S4 | The worker speaks **LSP JSON-RPC**; the page adapts it to Monaco providers with a thin hand-written client | It keeps the server's wire contract identical across VS Code, Zed, and the browser. `monaco-languageclient` pulls `@codingame/monaco-vscode-api` and pins Monaco versions; the adapter is reconsidered if it outgrows about 1,000 lines. |
| S5 | Highlighting comes from LSP semantic tokens plus a Monarch tokenizer that `pherolang grammar` generates from the `phero-highlight` tables | ADR 0003: no hand-written grammar, on any surface. |
| S6 | Every guided "break it" exercise is a committed edit with pinned expected diagnostic codes, tested in CI | A demo that is not tested rots silently; this one is a golden like `examples_artifacts`. |
| S7 | `/studio` is the second client-JS island, with its own gzip budget in `site/scripts/gate/budget.mjs`, loaded lazily; `phero-web`'s CSP gains `'wasm-unsafe-eval'` | The zero-JS rule (0002 R4) still governs every other page. `worker-src 'self'` is already present. |
| S8 | `/demo/hover` stays as the zero-JS, accessible reference | It is the fallback for readers without JavaScript and for assistive technology Monaco serves poorly (see Accessibility). |
| S9 | Studio-only panels read existing artifacts: impact from `graph::query::affected_by`, generated output from the pure backends, and verification from the `phero-evidence` receipt and register | Each panel states only what the toolchain established. A `tested` row is never shown as `proved`. |

## Costs

Everything in the *Estimate* column is unmeasured. The measured column can
be reproduced with the commands in
[Reproducing the spike](#reproducing-the-spike).

Measured 2026-12-03 on Rust 1.100.0 and Node 22, with the probe in
`tools/wasm-probe`. The probe runs the real compile pipeline on the
`examples/support` sources held in memory: `.mox`, `.actor`, `.evt`, `.dmn`
(with its decision table), and `.ddd` with its owned `.cmmn` case. It then
builds the semantic graph and runs `affected_by` on `Ticket`. It does not
link the LSP layer, `.ifml`, `.uc`, `.deploy`, `.intent`, `.rosetta`, or any
backend.

| Cost | Measured (probe) | Estimate (full worker) |
|---|---|---|
| wasm, `opt-level = "z"`, LTO, one codegen unit | 4,065,414 bytes raw; 1,200,395 gzip -9; **861,650 brotli -11** | 5–7 MB raw, 1.2–1.8 MB brotli once the LSP layer, `.ifml`, Rune, and the pure backends are linked |
| `wasm-opt -Oz` (binaryen 123) on top | 3,356,890 raw; 1,229,230 gzip; 914,489 brotli: **larger** compressed | Not worth a build step unless a later measurement says otherwise |
| Instantiate (Node 22, compiled module) | 16–21 ms | Similar in a browser worker after streaming compilation |
| Whole-application compile + graph + `affected_by` | First run 68–84 ms; warm 13–25 ms (native release: 11 ms) | Fast enough to recompile everything on each keystroke for an application of this size; salsa incrementality is a later optimisation, not a prerequisite |
| Cross-surface rejection | Renaming `refundCents` in `support.mox` yields 5 errors: 2 in `support.actor` (`when` conditions), 3 in `support.ddd` (invariant E0388, DTO member E0368, search document) | This is the S6 golden shape |
| Release build time (cold `target/`) | 3 min 8 s | The site build consumes a committed or cached artifact, not a fresh compile |
| Per-asset limit, Workers static assets | — | 25 MiB per file: about 4× headroom even at the uncompressed estimate |
| Monaco editor bundle | — | About 1 MB gzip for a minimal bundle (0002's estimate, still unmeasured) |
| Hosting | None: two more static assets | — |

### Worker payload budget

The worker's budget is **1,572,864 bytes (1.5 MiB) brotli -11 of the
`.wasm`**. `scripts/build-studio-wasm.sh` measures it on every build and
fails over budget, so CI and the release enforce it.

Measured 2026-12-03 on the full worker (ST3: the LSP layer and every surface
linked, `profile.studio` = `opt-level = "z"`, LTO, one codegen unit, panic
abort, stripped; wasm-bindgen 0.2.128):

| Build | Raw | gzip -9 | brotli -11 |
|---|---|---|---|
| wasm-bindgen output | 5,187,221 | 1,566,708 | 1,125,569 |
| plus `wasm-opt -Oz` (binaryen 123), as shipped | 4,571,815 | 1,708,621 | 1,225,000 |

`wasm-opt -Oz` again shrinks the raw module and grows the compressed one
(+99 KB brotli), as the spike found. The build keeps it by decision (ST3);
the numbers stay here so the trade-off can be revisited. The shipped worker
uses 78% of the budget. In Node 22 it answers `initialize` in about 3 ms,
opens a support surface in 15–50 ms, and resolves a cross-file definition
in about 25 ms.

### Page budget (ST4)

The `/studio` page is the site's second client-JS island. The site gate
(`site/scripts/gate/budget.mjs`) now measures each island as its entry
scripts plus every `/_astro` chunk reachable from them, lazy chunks and
workers included:

| Island | Measured (gzip -9) | Budget |
|---|---|---|
| `/studio` entry (the boot module, the page's only eager script) | 1.2 KB | 4 KB |
| `/studio` whole island (Monaco's curated editor build, its editor worker, the adapter, the generated Monarch tokenizers) | 936 KB | 1,200 KB |
| `/demo` graph explorer (unchanged) | 1.7 KB | 12 KB |

Monaco is about 90% of the island. It is imported as the editor API plus
only the contributions Studio uses, so none of Monaco's ~80 bundled
languages or its TypeScript/CSS/HTML/JSON workers ship. The language-service
`.wasm` is not counted here: it has its own budget above.

### Guided scenarios (ST5)

Decision S6 is `site/data/studio/scenarios.json`. Each scenario is a set of
edits to one file of `examples/support`, plus one sentence of narration.
An edit is a `find` text that must occur exactly once where it applies,
and its replacement. That locates the range in the current sources, so an
unrelated change to the example does not move it. A scenario's `expect`
maps every file `pherolang check` (project mode) then fails to the codes
attributed to it. The CLI test `crates/phero-cli/tests/cli/studio.rs`
writes `expect` (`PHERO_UPDATE_FIXTURES=1`) and byte-checks it; every
diagnostic a scenario produces must carry a code.

The same five scenarios run in two more places:

- `phero-lsp`'s `studio_scenarios_light_up_the_files_the_cli_pins` test,
  with every file open.
- The `/studio` browser gate, clicked in the sidebar.

Both require exactly the pinned files and codes, so the editor and the CLI
tell the same story. Making that true needed language-server fixes, listed
in the changelog:

- Open buffers of every surface win over disk.
- The compile memo is keyed on the whole import closure.
- Blocked imports are reported.
- An owned case's errors are routed from its owning design's compile.

The issue's starting set names the breakages; the scenarios keep the
edited file valid where they can. A renamed event, for example, is renamed
in its channels and subscriptions too. A file that breaks itself only
shows "imported … does not compile" downstream, which teaches nothing.

### Inspector panels (ST6)

Decision S9's three panels sit under the Problems panel, as one tab list.

- **Impact** sends `phero/impact` with the cursor. `phero-lsp` resolves the
  node exactly as hover and go-to-definition do, runs
  `graph::query::affected_by` on the live graph snapshot, and returns the
  envelope unchanged, plus a location for each node the span tables cover.
  The panel groups the results by surface and file. A located node opens
  its file.
- **Generated** sends `phero/generated` with the cursor or a class name. The
  server compiles the class's domain from the open buffers and runs the pure
  Rust, JSON Schema (wire profile) and Cedar backends in the worker. It
  returns the class's part of each output: its `struct` and `impl` items,
  its `$defs` entries, and the policies whose resource is the class or is
  unconstrained. A domain that does not compile returns its first error in
  place of each output.
- **Verification** is built with the page from
  `examples/artifacts/support.receipt.json`. It shows every register row the
  receipt embeds, with the receipt's status, its evidence kinds and its
  mutant result, plus the receipt's limits verbatim. The page fails to build
  on a status outside `proved`, `tested`, `argued` and `assumed`. In the
  browser, the page hashes each open buffer as the receipt did (SHA-256 of
  the file's bytes) and marks a file the receipt no longer covers. It needs
  no language service, so it is also shown in the fallback.

Both requests are ordinary JSON-RPC methods that `phero_lsp::service`
registers for every host, so any editor may send them. The backends add
about 75 KB brotli to the worker.

## Wasm blockers

Milestone ids (ST1, ST2, ...) refer to the delivery plan tracked on [#379](https://github.com/yestechgroup/pherolang/issues/379).

`cargo check --target wasm32-unknown-unknown`, crate by crate:

| Crate | Result |
|---|---|
| `phero-ir`, `phero-parser`, `phero-syntax`, `phero-expr`, `phero-ifml`, `phero-diagnostics`, `phero-highlight` | Clean, unchanged |
| `phero-vocab` | **Blocked:** `ureq` → `rustls` → `ring` → `getrandom` 0.2, which does not target `wasm32-unknown-unknown`. **Fixed alongside this ADR:** the HTTP fetch moved behind a default `http` feature. The workspace dependency has `default-features = false`, and only `phero-cli` enables `http` (it hosts `pherolang vocab fetch`). |
| `phero-driver` | Clean once `phero-vocab` is fixed. salsa 0.28 (rayon, parking_lot, crossbeam), dsntk, oxc via `xstate-parser`, and `creusot-std` all compile, and the probe runs single-threaded without touching a thread. |
| `phero-lsp` | **Blocked:** the workspace `tokio` features `rt-multi-thread` and `io-std` (used only by `run_stdio`) are rejected on wasm. `tower-lsp-server` 0.23 has a `runtime-agnostic` feature, so the fix is feature gating (ST2), not a rewrite. The direct `std::fs` calls compile but fail at runtime; the `Vfs` seam (S3) replaces them. |
| JavaScript imports | chrono's default `wasmbind` feature, through dsntk, adds wasm-bindgen imports. The probe stubs them to throw and they are never called, so the compile path needs no JavaScript. The real worker runs wasm-bindgen anyway. |

Every blocker above is resolved: ST1 made the compile path wasm-clean behind
the `HostFs` seam and a CI `wasm32` check, and ST2 moved the stdio runtime
behind a feature. The table records the state the decision was made in.

The driver's one runtime filesystem leak, the vocabulary snapshot read in
`lower/vocabulary.rs`, compiled but returned "not found" in a worker. ST1
made vocabulary snapshots host input (`DomainImports.vocab`); only the
`fs`-gated fallback reads the disk.

## Accessibility

Monaco has a screen-reader mode, but its hover widgets, virtualized
rendering, and keyboard model are not equivalent to ordinary document
content. Studio therefore makes no accessibility claim beyond Monaco's own,
and every page that links to Studio links to `/demo/hover` too. The Problems
panel and the inspector panels are ordinary DOM outside the editor, so
diagnostics are always readable without the editor's hover. The site gate's
Studio check (`site/scripts/gate/studio.mjs`) runs axe on the ready page,
on the inspector panels, and on the fallback, and fails on any serious or
critical violation.

## Failure behaviour

If the wasm module fails to load or the worker crashes, Studio shows the
files read-only with the precomputed SH4 highlighting and a visible
"language service unavailable" banner. It never shows an empty Problems panel
as if the model were valid: an absent service and a clean model look
different.

## Delivery

Every milestone of the delivery plan on
[#379](https://github.com/yestechgroup/pherolang/issues/379) is merged.

| Milestone | Pull request | Done when, as checked |
|---|---|---|
| ST0 wasm32 spike | [#494](https://github.com/yestechgroup/pherolang/pull/494) (this ADR) | `tools/wasm-probe` reproduces the [spike numbers](#reproducing-the-spike) |
| ST1 wasm-clean compile path, ST2 `HostFs` seam | [#495](https://github.com/yestechgroup/pherolang/pull/495) | The `wasm32` check runs in `scripts/ci-local.sh build`; the LSP suites pass unchanged |
| ST3 `phero-lsp-wasm` worker | [#496](https://github.com/yestechgroup/pherolang/pull/496) | `scripts/ci-local.sh studio` drives the worker from Node and enforces the payload budget |
| ST4 `/studio` | [#497](https://github.com/yestechgroup/pherolang/pull/497) | The site gate's Studio check breaks `support.mox` in Chromium under the production CSP and sees the dependent files light up |
| ST5 guided scenarios | [#499](https://github.com/yestechgroup/pherolang/pull/499) | The CLI, `phero-lsp` and the browser gate pin the same files and codes |
| ST6 inspector panels | [#500](https://github.com/yestechgroup/pherolang/pull/500) | Each panel reads an artifact: the graph, the pure backends, the receipt |
| ST7 richer hover | [#502](https://github.com/yestechgroup/pherolang/pull/502) | Lives in `phero-lsp`, so every editor gets it |

The adapter stayed thin: `adapter.ts` and `lsp-client.ts` together are about
400 lines, well under the 1,000-line threshold of S4. With the backends and
the ST7 hover linked, the shipped worker measured 1,335,845 bytes brotli
(5,000,782 raw, 1,861,290 gzip) on 2026-12-03: 85% of its budget.

**Production availability.** The site serves the *released* worker.
`phero-web`'s `build` runs `sync-studio --allow-missing --when-deploying`,
which, on a deploy build only (Cloudflare Workers Builds, or a job that sets
`PHERO_STUDIO_SYNC=1`), installs `pherolang-studio-<version>.tar.gz` for the
workspace version. Until this was wired, no deploy installed the worker,
and production always showed the fallback. The release workflow publishes
the asset from v0.5.0 on; v0.4.0 predates it. Until v0.5.0 is published,
`/studio` ships its read-only fallback, as
[Failure behaviour](#failure-behaviour) specifies, and the build log says
so. The production build that follows the release's publication is the
first to serve the worker ([RELEASE-0.5.0.md](../RELEASE-0.5.0.md)).

## What is deferred

- **Arbitrary projects.** Studio opens the `support` application. Uploading
  or creating files is out of scope.
- **Code generation in the editor.** Generated output (S9) is a read-only
  panel, not a target the reader configures.
- **Richer hover.** Invariants, `when` guards, operation bodies, `explain`
  text, and inlay hints belong in `phero-lsp` itself, so every editor gets
  them. They were their own milestone (ST7), not Studio work. Studio shows
  the hover with no change of its own. Inlay hints are opt-in, and Studio
  does not opt in ([LSP contract](../GRAPH.md#the-lsp-contract)).
- **A hosted service.** It is not needed for one fixed application; it
  becomes a question only if Studio ever opens user projects too large for
  a worker.

## Alternatives considered

| Alternative | Why not |
|---|---|
| A hosted `pherolang lsp` sidecar over a WebSocket (Containers or Durable Objects) | It gives up the site's static posture for one route: duration billing, cold starts, per-session isolation, and an abuse surface on a public page. Its one advantage, no porting work, is small because the compiler already takes text. |
| A TypeScript language service, or hover data precomputed for Monaco | It is a second implementation of the compiler. The demo would prove the second implementation, not the compiler. |
| `monaco-languageclient` with `@codingame/monaco-vscode-api` | It brings a large part of the VS Code workbench and couples the Monaco version to it. Revisit if the hand-written adapter (S4) stops being thin. |
| CodeMirror 6 with `@codemirror/lsp-client` | It is smaller, but issue #379 asks for a traditional IDE feel, and Monaco is what readers recognise. The worker and transport are editor-independent, so this stays a cheap switch. |
| Keep extending `/demo/hover` | It cannot accept edits, so it cannot show a rejection. |

## Consequences

- `phero-lsp` gains a `Vfs` seam and loses its hard tokio dependency in the
  library path. Native editors see no behaviour change.
- `phero-vocab` splits its pure snapshot code from its HTTP fetch, and the
  driver stops reading vocabulary snapshots from disk during lowering. Both
  are improvements to the filesystem-free contract on their own.
- The site gains a JavaScript and wasm payload on one route, with its own
  budget and gate.
- Reversal is cheap: the worker transport and the `Vfs` seam are useful to
  any future host, and removing `/studio` touches nothing else.

## Reproducing the spike

```sh
rustup target add wasm32-unknown-unknown
cargo check --target wasm32-unknown-unknown -p phero-driver
cd tools/wasm-probe
cargo run --release --example native          # the native baseline
cargo build --release --target wasm32-unknown-unknown --lib
node run.mjs target/wasm32-unknown-unknown/release/phero_wasm_probe.wasm ../../examples/support/support.mox ok
node run.mjs target/wasm32-unknown-unknown/release/phero_wasm_probe.wasm ../../examples/support/support.mox break
```

The sizes above are `wc -c` of the `.wasm`, of `gzip -9`, and of Node's
`zlib.brotliCompressSync` at quality 11.
