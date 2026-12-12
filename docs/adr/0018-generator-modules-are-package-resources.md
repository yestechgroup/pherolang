# ADR 0018: Generator modules are package resources that pherolang distributes but never runs

* Issue: [#338](https://github.com/yestechgroup/pherolang/issues/338) (package and module management epic)
* Status: proposed
* Extends: #338's requirements draft (FR-02, FR-03, FR-05, FR-08, FR-10, FR-12; architectural principle 12)
* Related: [0005](0005-shared-surface-kernel-layering.md) D1 (typed per-surface artifacts are the wire IR, consumed externally),
  [0014](0014-ddd-applications-own-their-cases.md) (codegraph consumes the design artifact),
  [codegraph ADR 0001](https://github.com/magick93/codegraph/blob/main/docs/adr/0001-generator-modules-via-extism.md)
  (the generator module ABI, views and sandbox)

## Context

Issue #338 designs a package system for **models**:

- PURL identity (`pkg:phero/<namespace>/<name>@<version>`)
- `phero.toml` and `phero.lock`
- package-qualified imports across every surface

Its vision ends with "combine [packages] and generate an application". The
generation half lives outside this repository, by ADR 0005 D1: codegraph
consumes the artifacts and owns code generation. Codegraph ADR 0001 opens
that generation step to third parties. Targets such as C#, Flutter or
Microsoft SQL Server DDL can ship as **generator modules**: WebAssembly
plugins, loaded with Extism, that take target-neutral views of the resolved
model and return files.

Those modules need the same things #338 provides for models: an identity, a
version, a digest, a source (registry, Git, local path), reproducible
resolution and an SBOM entry. A second, codegraph-only package manager for
`.wasm` files would duplicate all of that and split one project's
supply chain across two lockfiles.

#338 also draws two lines that a generator module must not cross:

- **FR-10:** "Package installation and compilation must not execute
  arbitrary package-provided scripts."
- **Principle 12** and *Out of scope:* package management "must not become a
  general-purpose code execution environment", and the first release does
  not "introduce arbitrary runtime plugins".

The triage comment on #338 sequences the whole epic after the v0.7 wire
freeze, and requires a phase-0 design ADR before any implementation. This
ADR is input to that phase 0. It is not a request to start implementation.

## Decision

### D1 — A generator module is a package resource, not a new package system

A Phero package may carry generator modules alongside, or instead of, model
resources. FR-03 gains one resource type: `.wasm`, valid only when a
`[[generators]]` entry in `phero.toml` declares it. A loose `.wasm` file is a
packaging error.

```toml
# phero.toml
[package]
name      = "flutter-ui"
namespace = "nz.co.yestech"
version   = "0.3.0"

[[generators]]
module  = "generators/flutter_ui.wasm"      # package-relative path
abi     = "codegraph-module/1"
targets = ["ui.flutter"]
views   = { "codegraph.types" = "^1", "codegraph.domain" = "^1", "codegraph.ui" = "^1" }
```

A package may mix both kinds of resource. For example, a financial-domain
package can ship its `.mox` and `.ddd` models together with a C# generator
tuned for them.

The `abi`, `targets` and `views` fields are **metadata pherolang validates
for shape and displays**. Their meaning is defined by the host (codegraph
ADR 0001 D2/D3). pherolang does not interpret view names.

### D2 — pherolang resolves, verifies and materialises modules; it never executes them

The boundary is the same as for models: package resolution stays
independent of compilation (#338 principle 6). For generators it is
stronger: **no pherolang command loads, instantiates or calls a `.wasm`
module.** That covers `phero pkg install`, `update`, `verify`, `vendor`,
every compile entry point, `pherolang gen` and the LSP. The only thing
pherolang does with module bytes is hash them.

A module runs only inside a generator host, today codegraph, which the
project has explicitly configured to use that module for a named target.
The host runs it in a sandbox with no ambient authority:

- no WASI
- no network hosts
- no filesystem paths
- memory, time and fuel limits
- a host-side policy on which output paths are allowed

This reads #338's constraints precisely, and does not relax them:

| #338 text | How generator modules satisfy it |
|---|---|
| FR-10: install and compilation do not execute package scripts | Install and compilation never touch module code (D2). |
| Principle 12: not a general-purpose code execution environment | A module is a pure function from views to files. It has no I/O, no clock and no entropy, so it cannot be used as a general execution environment. |
| Out of scope: arbitrary runtime plugins | Modules are not plugins of pherolang or of the generated application. They are build-time functions of the generator host, under that host's sandbox contract. |

### D3 — The lockfile pins module digests, and the host trusts only the lockfile

For each generator, `phero.lock` records the package PURL, the
package-relative module path, and the **sha256 of the `.wasm` bytes**,
alongside the package content digest that FR-05 already requires:

```toml
# phero.lock (excerpt)
[[package]]
purl   = "pkg:phero/nz.co.yestech/flutter-ui@0.3.0"
source = "registry+https://registry.example/phero"
digest = "sha256:5c1e…"            # whole-package digest (FR-05)

[[package.generators]]
module  = "generators/flutter_ui.wasm"
sha256  = "9f2c…"
abi     = "codegraph-module/1"
targets = ["ui.flutter"]
```

The host passes this sha256 straight into the Extism manifest's `hash`
field, so a module that changes after locking fails to load. The precedent is
`phero-vocab`'s `model.lock`:

- Remote content is fetched only by an explicit command.
- Generation reads only materialised, digest-checked files.
- Generation never makes a network request.

### D4 — Identity and SBOM

- A package that contains generators keeps the ordinary `phero` PURL type.
  The optional qualifier `?kind=generator` may be used in SBOMs and
  `phero pkg search` filters. It is informative, not part of identity.
- An SBOM produced for a generation run lists every module the host
  executed, with PURL and module sha256. That answers "which code produced
  this file" with the same tooling FR-10 and the interoperability NFR
  already target.

### D5 — Inspection extends FR-12

- `phero pkg info` shows, for each generator: ABI, targets, consumed views
  and module digest.
- `phero pkg verify` re-hashes module bytes against `phero.lock`.
- `phero pkg tree --generators` shows which package provides which target.

None of these instantiate the module (D2).

### D6 — Hosts are not blocked on this ADR

Codegraph ADR 0001 lets a project point at a module by local path or URL
plus sha256, before #338 lands. When #338 ships, the same configuration
takes `package = "pkg:phero/…"`, and the path and digest come from
`phero.lock`. The ABI does not depend on how the module was obtained.

### D7 — Sequencing

This ADR adds no wire or contract change to pherolang before the 1.0 freeze:

- It changes no artifact, no compile entry point and no import resolution.
- Its manifest and lockfile fields are part of #338's phase-0 design and
  land with it.
- The module ABI and view contracts are owned and versioned by codegraph,
  not by `phero-ir`.

## Costs

- **`phero.toml` and `phero.lock` gain a section** that only generator
  packages use. Their schemas, which #338 requires to be independently
  versioned, must include it from the first version, or must add it as a
  minor schema revision.
- **pherolang validates metadata it does not interpret.** A malformed
  `views` range is caught at publish time only syntactically; whether a host
  can satisfy it is the host's check.
- **Registry policy must cover binaries.** A `.wasm` file is opaque in
  review in a way a `.mox` file is not. Immutable releases, digests and
  provenance (FR-08, FR-10) carry more weight for these packages, and a
  registry may want to require reproducible-build provenance for them.
- **Two repositories share one feature.** Package-side changes land here,
  and ABI changes land in codegraph. The `abi` string is the coupling
  point, and it is versioned on purpose.

## Alternatives considered

| Alternative | Why rejected |
|---|---|
| A separate codegraph package manager for modules | Duplicates identity, resolution, lockfile, registry, provenance and SBOM, and splits a project's supply chain in two. |
| Keep generators out of packages: modules by URL only | Loses versioned dependency resolution and the shared lockfile. "Domain model plus its tuned generator" can no longer be one package. |
| Let pherolang run modules (`pherolang gen --target ui.flutter`) | Puts code execution inside the compiler's toolchain, against #338 principle 12 and ADR 0005 D1, which keeps code generation in the external consumer. |
| Treat modules as ordinary resources with no manifest entry | pherolang could not show, verify or filter them. It would also make "a `.wasm` file in a model package" ambiguous. |
| Ship generators as template packs (text templates, no code) | Nothing to execute, but cannot express type mapping, naming policy or target logic. Codegraph ADR 0001 keeps template packs for restyling native output only. |

## Consequences

- #338's requirements draft gains generator support without weakening
  FR-10 or principle 12. The phase-0 package ADR should fold in D1–D5.
- Third-party targets (C#, Flutter, SwiftUI, MSSQL) become ordinary,
  versioned, lockable Phero packages that are independent of codegraph
  releases.
- Success criterion 10 of #338 ("package and publish an immutable release")
  covers generator packages unchanged.
- The compiler, `phero-ir` and every surface are untouched. The 1.0 freeze
  is not affected.
- A future generator host other than codegraph can consume the same packages
  by implementing the codegraph module ABI. That ABI is the contract, not
  codegraph's internals.
