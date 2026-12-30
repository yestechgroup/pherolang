# The unified semantic graph

`pherolang graph build` compiles a tree of model files into **one queryable,
versioned artifact**: `phero_ir::graph::GraphModel`. It is the substrate for
impact analysis, `graph query`, the MCP server (v0.6), Studio, and AI
agents — the answer to "what is affected if I change capability X" is a
query, not a human reading eight artifacts.

The artifact is **derived, never parsed**: it is built from the compiled
artifacts of every surface after checking, plus the import edges only the
host can resolve (wire artifacts are span-free and, except `.ifml`
imports, path-free). The builder lives in `phero_driver::graph`; the wire
shape lives in `crates/phero-ir/src/graph.rs`.

## Wire contract

The [wire format contract](../crates/phero-ir/src/lib.rs) applies unchanged,
with `GRAPH_MODEL_FORMAT_VERSION` as the independent marker (wire contract
rule 10, the `ActorModel`/`IfmlManifest` precedent):

| Rule | Expectation |
|---|---|
| Casing | struct fields `camelCase`; `kind` values bare `camelCase` (`serviceOperation`, `caseFileItem`, `opaqueGrant`, …) |
| Tagging | `effect` / `sessionKind` reuse `phero_ir::GrantEffect` / `phero_ir::SessionKind` as bare strings; no adjacent tagging in this root |
| Empty | `GraphModel::default()` serializes as **exactly** `{"formatVersion":1}` |
| Gate | `GraphModel::from_json` rejects absent and non-1 versions with `IrError::UnsupportedFormatVersion` |
| Forward compat | unknown JSON fields are ignored; unknown `kind` values survive a round-trip |
| Equality | `Eq` — the graph carries no floating-point values |
| Provenance | **no** `pheroVersion` stamp — goldens must not churn on release bumps |

### The open kind vocabulary

Node and edge kinds are **string-typed**, not a closed Rust enum — the one
deliberate departure from the house enum style. A closed enum cannot grow
additively (serde rejects unknown tags), and this artifact must not need a
breaking change before the v0.7 freeze. The v1 constants live in
`phero_ir::graph::kinds`; new kinds are new string values.

**Additive-change policy.** Growth is additive only:

- a new node/edge kind is a new `kinds` constant (readers that do not know
  it keep it intact through a round-trip);
- a new field is `#[serde(default)]`, plus `skip_serializing_if` when
  commonly empty, so older artifacts stay byte-identical;
- an incompatible reshape bumps `GRAPH_MODEL_FORMAT_VERSION` — a breaking
  change, which v0.3–v0.6 must not need.

### Node ids

A node id has the shape `<kind>:<file>#<name>`:

- `<file>` is the declaring file as a **root-relative POSIX display path**
  (no absolute paths, no `\` separators) — the same path the node's
  `file` field carries;
- `<name>` is surface-qualified: `nz.example.support.Ticket` (`.mox`),
  `Support.RaiseRefund` (`.actor` capability), `SupportDesk.desk.TicketService.raiseRefund`
  (`.ddd` service operation), `Support.RaiseRefund` (`.evt`),
  `Case.Item` (`.cmmn`).

File attribution is a node's `file` field: **there are no `declares`
edges**.

The `<Model>` prefix is the surface's own model name where the artifact
carries one (`.dmn`'s `decision_model <name>`, a `.ddd`'s
`application <name>`), else the file stem (`support.evt` →
`support.TicketRaised`, a module-less design, an `.ifml` flow).

## Applications

Import-connected applications are the union-find components over
canonicalized import paths — the same relation `check`'s union integrity
pass uses (`phero_driver::applications`). A `.mox` file that other surfaces
import is a **bridge node**: it joins its importers into one application
without contributing nodes of its own beyond its domain declarations.
Unrelated applications in one tree never cross-check, and an import that
leaves the checked set contributes no edge.

**Pools follow the application, not the directory.** The compile-time
joins — the `.ddd` capability clause against `.actor` policies
(pherolang#128), the `.ddd` `invokes`/`inject decision` links against `.dmn`
models (pherolang#78), and the `.actor` grant coverage against `.ddd`
designs — resolve inside the compiled file's application component only.
Two applications sharing a directory (or a checked tree) never see each
other's capabilities, decisions, or designs, and a file whose application
holds no counterpart surface keeps the plain compile behavior (the join is
silent). The CLI pools from its project snapshot's component; the LSP pools
from the open document's directory snapshot, scoped by the same relation.

`applications[].id` is the authored `application <Name>` when the
import-connected component contains exactly one `.ddd` **root**; otherwise
it is the component's smallest member path. A `.ddd` **fragment** is part of
its root's application: the root's `.ddd` import edges put the fragment file
in the component (so it rides in `applications[].files`), and its module
members are merged into the root's one design artifact — never a separate
design application. `applications[].files` and `.packages` are sorted.

A `.mox` that `import rune`s Rune files is in one application with them
(RN14): its outcome's imports are the named `.rosetta` files plus the pool
files of the namespace closure its lowering read. A `.rosetta` file's
imports are the other user files of its own resolved closure, so Rune files
that import each other's namespaces cluster too.

## The `pherolang graph build` command

```sh
pherolang graph build <paths>... [-o <file>]
```

`graph` is a pure namespace with two required verbs — `build` (this section)
and `query` ([below](#queries)) — so no input path can ever be mistaken for a
verb: a directory literally named `query` is an ordinary `build` input
(issue #257).

Compiles every input and emits **one** `GraphModel` — pretty-printed
(2-space) JSON — to stdout, or to `-o <file>`. Directories enter **project
mode** exactly like `check`/`build`: every supported surface under the tree
is gathered into one snapshot, each file compiles independently with its
imports resolving map-first, sibling artifacts are reused compile-once, the
capability/design/decision joins run scoped to each file's import-connected
application, and formatter-golden `X.fmt.<ext>` files are skipped. Explicit
files compile in their own context, like `build`.

**No second compile.** The pipeline hands the builder each file's
already-computed typed artifact and resolved imports — one `GraphInputs`
bucket per surface, `GraphFile` rows carrying the display path, the
host-normalized key, and the imports the surface's reader resolved
(`SurfaceOutcome.artifact`/`.imports` in `crates/phero-cli/src/commands/`;
`.ifml`'s imports ride the same field). The builder never re-reads a source
or re-compiles a file, and `check`/`ir`/`build` ignore those two fields, so
their output stays byte-identical.

Emission is **best-effort over the compiling subset** (the `build`
precedent): a failing file renders its diagnostics per file and contributes
nothing, and the command still writes the graph for everything that
compiled, exiting `1`. Unresolved wiring never becomes an edge — it stays
the compiler's diagnostic, not a guessed binding.

### One surface table, one compile pipeline

Classification lives in **one surface table**, `phero_parser::Surface`
(`crates/phero-parser/src/surface.rs`), re-exported by the driver as
`phero_driver::SurfaceKind`: the CLI's `is_*_file` helpers, its
project snapshot's written-import dispatch, `verify`'s receipt kinds, and the
LSP's document/snapshot decode all delegate to it (the LSP's `DocumentSurface`
classifier adds only the "not a Phero Lang surface" case).

`commands/pipeline.rs::compile_one` is the CLI's single per-surface
dispatch — an exhaustive match with no `_` arm, pinned by
`every_surface_kind_compiles_through_compile_one` — behind `check`, `ir`,
`build`, `graph build`, `verify`, and the union pass's phase-2 re-check.
Its `CompileContext` carries the project snapshot (the sibling scope and
cache), `--expand`, JSON serialization, and the reporting mode (`Always` for
the commands, `OnFailure` for the union pass's re-check, which stays silent
when it agrees with phase 1).

A new surface is one enum edit (its `of_extension` arm, `ALL` entry, and
id/display/alias rows) plus one pipeline arm and each host's own arm — never
a second enum or a new `is_*_file` tower.

### Display paths and the base rule

Every emitted path — node ids, `file` fields, `applications[].files` — is
**root-relative POSIX**. The base is the common ancestor of the input roots:

- directories were given → the common ancestor of those directory arguments;
- only explicit files → the common ancestor of their directories.

Display paths are relative to that base, `/`-separated, with `.` components
dropped. The host-normalized absolute keys (`path`/`imports`, canonicalized
where the file exists) are used for clustering and import matching only and
are never emitted — so two machines and two runs serialize byte-identically.

### The examples golden

`examples/artifacts/examples.graph.json` pins the whole `examples/` tree with
base `examples/` — every surface, the support stack, and the unrelated
applications clustered together:

```sh
pherolang graph build examples/ -o /tmp/examples.graph.json
diff /tmp/examples.graph.json examples/artifacts/examples.graph.json
PHERO_UPDATE_FIXTURES=1 cargo test -p phero-cli --test cli graph
```

Every file under the tree compiles and every application is coherent, so
both `graph build examples/` and `check examples/` exit `0`: `orders.ddd` no
longer resolves its `PlaceOrder` capability against `support.actor`'s names
(the two files belong to different applications — pherolang#249), and each
application's events/actions are wired to its own design (pherolang#258). The
best-effort emission path (a failing file renders its diagnostics, the
artifact covers the compiling subset, the command exits `1`) is still the
contract; it is just not exercised by `examples/` any more. The two
design-bearing components take their authored names — `Orders` and
`SupportDesk` — because each holds exactly one `.ddd` root (DD8).

## Nodes (v1)

| kind | declares | name shape |
|---|---|---|
| `file` | one compiled file | display path |
| `class` | `.mox` class / interface / register | `<package>.<Class>` |
| `enum` | `.mox` enum | `<package>.<Enum>` |
| `datatype` | `.mox` datatype | `<package>.<Type>` |
| `feature` | class attribute, containment, reference, container, derived feature | `<package>.<Class>.<feature>` |
| `operation` | `.mox` operation | `<package>.<Class>.<op>` |
| `actor` | `.actor` actor (inline `.mox` actors blocks too) | `<Block>.<Actor>` |
| `capability` | `.actor` capability | `<Block>.<Capability>` |
| `intent` | `.intent` requirement | the stable id as written (`REFUND-001`) |
| `designApplication` | `.ddd` application root (one per application; its imported fragments merge into it) | `<App>` |
| `module` | `.ddd` module, and an `.ifml` module declaration (one declaration per pattern) | `<App>.<module>` (`.ddd`), `<Module>` (`.ifml`) |
| `service` | `.ddd` service | `<App>.<module>.<Service>` |
| `serviceOperation` | `.ddd` service operation | `<App>.<module>.<Service>.<op>` |
| `repository` | `.ddd` repository | `<App>.<module>.<Repository>` |
| `repositoryOperation` | `.ddd` repository operation | `<App>.<module>.<Repository>.<op>` |
| `search` | `.ddd` search | `<App>.<module>.<Search>` |
| `dto` | `.ddd` DTO boundary — a projection (`dto X from Y { … }`) or a standalone (`dto X { … }`) `dto` design; a mirror DTO emits none (its boundary name is its source class's `class` node) | `<App>.<module>.<DTO>` |
| `stateMachine` | `.ddd` entity machine | `<App>.<module>.<Class>` (`attributes["field"]` = the state-carrying feature) |
| `transition` | machine transition | `<machine>.<from>-><to>`, suffixed `~<n>` (n ≥ 2) when a pair repeats |
| `error` | declared `.ddd` error, application-scoped or module-private | `<App>.<Error>` (application scope), `<App>.<module>.<Error>` (module scope); the standard prelude is implicit and has no node |
| `decisionModel` | `.dmn` model | `<Model>` |
| `decision` | `.dmn` decision | `<Model>.<Decision>` |
| `decisionService` | `.dmn` decision service | `<Model>.<Service>` |
| `bkm` | `.dmn` business knowledge model | `<Model>.<BKM>` |
| `inputData` | `.dmn` input data | `<Model>.<Input>` |
| `knowledgeSource` | `.dmn` knowledge source | `<Model>.<Source>` |
| `event` | `.evt` event | `<Model>.<Event>` |
| `channel` | `.evt` channel | `<Model>.<Channel>` |
| `subscription` | `.evt` subscription | `<Model>.<Subscription>` |
| `flow` | `.ifml` entry flow | `<flow file stem>` |
| `view` | `.ifml` view | `<View>` |
| `container` | `.ifml` container | its declaration path: `<View>.<Container>` (nested containers extend the path) |
| `component` | `.ifml` component | its declaration path: `<View>.<component>` (a component inside a container is `<View>.<Container>.<component>`) |
| `action` | `.ifml` action (top-level declaration) | `<action>` |
| `command` | `.ifml` CLI command | `<command>`; a subcommand joins the path (`<command>.<sub>`) |
| `useCase` | `.uc` use case | `<UseCase>` |
| `case` | `.cmmn` case | `<Case>` |
| `planItem` | `.cmmn` plan item | `<Case>.<Item>` |
| `caseFileItem` | `.cmmn` case-file item | `<Case>.<Item>` |
| `caseRole` | `.cmmn` case role | `<Case>.<Role>` |
| `deployApplication` | `.deploy` application | `<App>` |
| `deployComponent` | `.deploy` component | `<App>.<Component>` |
| `deployProfile` | `.deploy` profile | `<Profile>` |
| `deployment` | `.deploy` deployment | `<App>.<Deployment>` |
| `runeNamespace` | `.rosetta` namespace (one per file) | `<namespace>` |
| `runeType` | `.rosetta` `type`, `choice`, `typeAlias`, `basicType`, `recordType` | `<namespace>.<Type>` |
| `runeEnum` | `.rosetta` `enum` | `<namespace>.<Enum>` |
| `runeEnumValue` | `.rosetta` enum value | `<namespace>.<Enum>.<VALUE>` |
| `runeAttribute` | attribute of a `.rosetta` type or annotation, and a choice option (named by its type) | `<namespace>.<Type>.<attribute>` |
| `runeFunction` | `.rosetta` `func` and `library function` | `<namespace>.<function>` |
| `runeRule` | `.rosetta` reporting or eligibility rule | `<namespace>.<Rule>` |
| `runeAnnotation` | `.rosetta` `annotation` declaration | `<namespace>.<annotation>` |
| `platformCapability` | one word of the `.deploy` closed target-capability vocabulary a component's `requires` clause names (no model file declares it — see [Platform capabilities](#platform-capabilities-pherolang262)) | the word as written (`longRunningProcess`) |

A `.ddd` DTO boundary (DD3) is a `dto` node when it is a projection or a
standalone declaration: a projection also carries a `designs` edge
(`via=dto`) to its source class, a standalone DTO designs nothing, and a
mirror DTO's boundary name is its source class's `class` node, so it emits
no second one.

### Platform capabilities (pherolang#262)

A `.deploy` component's `requires` clause names the **closed platform
vocabulary** in `crates/phero-driver/src/deploy.rs`
(`longRunningProcess`, `persistentFilesystem`, `sqlDatabase`, `container`,
`backgroundWorker`, `horizontalScaling`, `edgeExecution`,
`statefulProcess`) — not a `.actor` capability. The graph keeps the two
namespaces apart: the clause produces a `requires` edge (`via=deploy`) to a
`platformCapability` node, never to a same-named policy capability or
actor.

- **One node per application and word**, anchored at the application's
  first deploy file by display path. Every component in the application
  that requires the word shares that node, so `affected-by` and `list
  --kind platformCapability` answer application-wide and no file invents a
  same-named twin. The anchor is display-path order, so shuffled input
  order stays byte-identical.
- **No declaration site.** The vocabulary is the driver's table, not a
  model file, so the node has none — the same family as the `file` and
  `.ifml` `flow` nodes. The editor's go-to-definition lands on the first
  written `requires` mention of the word in the anchor file (the nearest
  source-backed site), and hover names the targets that provide it (the
  driver's target tables) plus the components that require it. Rename is
  refused: renaming the word would be an unknown capability at compile
  time.
- **No invention.** A word outside the vocabulary gets no node and no
  edge — the deploy compiler already reported it as an unknown capability.

### Rune nodes (RN14)

The Rune nodes are read from the file's own `files[]` entry of its
`phero_ir::rune::RuneModel` artifact, so the graph never re-parses. Reports are
anonymous and emit no node; rule sources, schemas, bodies, corpora,
segments, meta types and the `com.rosetta.model` builtins are not nodes
either. The class, enum or datatype an `import rune` lowered keeps its
`.mox` node and links to its Rune source with `lowersFrom`, so `affected-by`
on a Rune type reaches the lowered class and everything that uses it.

## Edges (v1)

**Direction convention: `from` depends on / references / is owned by
`to`.** `affected-by X` is therefore the reverse closure and always reads
"X changed ⇒ these may be affected". The one object-graph edge is
`contains` (container → contained).

| kind | from → to | attributes |
|---|---|---|
| `imports` | importer file → imported file | — |
| `memberOf` | member → owner symbol (a Rune attribute or enum value → its element) | — |
| `extends` | class/actor/Rune type or enum → parent | — |
| `lowersFrom` | `.mox` class/enum/datatype lowered by `import rune` → its `runeType`/`runeEnum` (same qualified name, same application) | — |
| `contains` / `refers` | class → class | `feature` |
| `opposite` | feature → opposite feature | `feature` |
| `typeOf` | feature/op/event/case item/participant/op output/Rune attribute → type node (a Rune builtin has no node, so no edge) | `field`, `role=return\|param` |
| `on` | capability → class | — |
| `carries` | serviceOperation/search → capability | — |
| `permits` / `forbids` | actor → capability | `effect`, `when`, `sessionKind`, `obligations` |
| `opaqueGrant` | actor → file (bare `cedar { … }`) | — |
| `delegates` | receiver actor → capability | `effect`, `fromActor`, `delegation`, `purpose`, `via` (the grant-record class of a data-backed delegation, pherolang#501) |
| `actsFor` | actor → the class of its `member of` clause (pherolang#501) | — |
| `grantedVia` | receiver actor → grant-record class of a data-backed delegation (pherolang#501) | `delegation`, `grantee`, `grantor` |
| `excludes` | capability → capability (`never_both`, both directions emitted) | — |
| `requires` | view/command/caseRole/useCase → capability\|actor; deployComponent → platformCapability | `via=requires\|roles\|deploy\|ucStep` |
| `invokesDecision` | service op / service / plan item → decision\|decisionService | `via`, `pin` |
| `binds` | `.ifml` action → serviceOperation | `ambiguous` |
| `realizes` | useCase → serviceOperation | — |
| `executes` | planItem → serviceOperation | — |
| `emits` | serviceOperation/decision → event | `when` |
| `publishes` | channel → event | — |
| `subscribes` | subscription → event | — |
| `delivers` | subscription → deployComponent | — |
| `publishedFrom` | integration event → the domain event a `publish X as Y` mapping publishes it from (pherolang#462) | — |
| `transports` | deployProfile → channel (a profile's `transports` entry; the channel named `<contract stem>.<channel>`, pherolang#462) | `transport` |
| `navigates` / `refreshes` / `invokesAction` | view/component/command source → view/container/component/action | `trigger`, `source` |
| `data` | `.ifml` component → class | `asWritten` |
| `readsFeature` | component/search → feature | `via=column\|filter\|sort\|text` |
| `bindsDesign` | deployComponent → module\|designApplication | `module` |
| `bindsFlow` | deployComponent → flow | `module` |
| `connects` | component → component | — |
| `usesModule` | view/command → module | `alias` |
| `designs` | repository/search/DTO boundary → class | `via=repository\|search\|dto` |
| `forwardsTo` | serviceOperation → repositoryOperation (or serviceOperation, when the delegation targets another service) | `operation` |
| `composes` | serviceOperation → serviceOperation (one edge per step of a composite operation, pherolang#525) | `operation`, `step` (0-based step index) |
| `injects` | service → repository | — |
| `triggers` | serviceOperation → transition | `ambiguous` |
| `throws` | serviceOperation/repositoryOperation → error | — (a prelude `throws` reference emits no edge: the prelude is implicit and has no node) |
| `assignedTo` | planItem → caseRole | — |
| `owns` | module → case (a `.ddd` `case "<path>";` member; CM1, ADR 0014 — the case node the `.cmmn` file contributes, resolved by the member's path relative to its declaring file, else by name in the application; pherolang#454) | `ambiguous` |
| `triggeredBy` | planItem → planItem, caseFileItem, event; case → caseFileItem, event | `criterion` (`entry` / `exit`, or `start` for a case's `start on` trigger, pherolang#463); `transition` (a dotted on-part's standard event or case-file transition); `ambiguous` — one edge per criterion on-part; a bare on-part resolves as an event of the application by last segment (pherolang#430) |
| `provides` | decisionService → decision | — |
| `usesProfile` | deployment → profile | — |
| `deploys` | deployment → deployApplication | `without`: the components the deployment leaves out, comma-joined; absent when none |
| `expresses` | intent → class / capability / event / view / command / serviceOperation / case / planItem / decision (an `element` link — the slot decides, never the kind, pherolang#472) | — |
| `verifiedBy` | intent → class (an `invariant` check's class) / decision / case / planItem (a `check` link) | — |

The two traceability kinds both point **from** the intent (issue
pherolang#363), so `affected-by` on an expressing element reaches the
requirements that state it and `dependencies` of a requirement names what
expresses and verifies it. An `op` link names a **service** operation (the
coverage pass's vocabulary); an `invariant` check names the class carrying
the invariants, which is the class's own node — `intent` is the only new
node kind. A link that does not resolve to exactly one node emits no edge
(the same unresolved-reference rule as every other reference).

## Node attributes

A node's `attributes` map carries the kind-specific facts that are not part
of its identity. v1 uses one: a `stateMachine`'s `field` (the designed
class feature holding the state). The field is additive on the wire
(omitted when empty), so attribute-less nodes stay byte-identical.

## Edges and unresolved references

Edge `from`/`to` are node ids; every edge is emitted only after both ends
exist in the node table, so the artifact is closed under its own edges. A
reference the node table cannot resolve produces **no edge** (see the
resolution rules) — it stays a compiler diagnostic, never a fabricated
binding.

## Resolution rules

The graph mirrors the compiler; it never invents a binding:

- Capability/actor names are block-local but pool across the file's
  import-connected application (`.ddd` clause resolution, `.ifml`
  `requires:`/`roles:`, `.uc` steps) — never across applications. One
  match binds; several emit all with `attributes["ambiguous"]="true"`.
- `action → operation` follows the #114 rule: ASCII-case-insensitive name
  equality; unique binds, several emit all with `ambiguous`.
- `.uc` step → operation: by name among the application's design
  operations. The step is not a node kind of its own, so it realizes through
  the use case's `realizes` edge and its capability requirements ride the
  same `requires` edge with `via=ucStep`.
- `.cmmn` `execute`: `package.Service.op` as written; decision-task
  `invokes`: `Model.Service`.
- `.evt` consumer → deploy component: exact name across the application's
  deploy applications.
- **Unresolved references produce no edge.** They remain compiler
  diagnostics; the graph is best-effort over the compiling subset.

## Determinism

- Nodes sort by `(application, file, id)`; edges by
  `(from, kind, to, serialized attribute tuple)`; exact duplicates
  collapse.
- Applications sort by `id` — the authored `application <Name>` when the
  component has exactly one `.ddd` root, else its smallest member path;
  `applications[].files` and `.packages` sort.
- Reversed or shuffled input order produces byte-identical JSON.
- No absolute paths, no `\` separators, no `pheroVersion`.

## Queries

The query surface runs on the artifact **alone** — no sources, no
recompile, no import resolver. It is the contract the v0.6 MCP `graph query`
tool and Studio wrap, so it is versioned and deterministic.

```sh
pherolang graph query <graph.json|-> node <ref> [--edges] [--pretty]
pherolang graph query <graph.json|-> list [--kind K] [--file F] [--application A] [--pretty]
pherolang graph query <graph.json|-> affected-by <ref> [--kinds K,…] [--direction dependents|dependencies] [--pretty]
pherolang graph query <graph.json|-> dependencies <ref> [--pretty]
```

`-` reads the artifact from stdin. `--pretty` changes whitespace only.
`pherolang graph build <paths>...` (compile) and `pherolang graph query …`
(query) are sibling verbs under the `graph` namespace: one is always
required, so an input path can never be mistaken for a verb (a directory
literally named `query` is an ordinary `build` input).

### Reference resolution

A `<ref>` resolves **exact id → exact name → unique name suffix**:

```sh
pherolang graph query g.json node 'capability:support/support.actor#Support.RaiseRefund'  # id
pherolang graph query g.json node 'Support.RaiseRefund'                           # name
pherolang graph query g.json node 'TicketService.raiseRefund'                     # suffix
```

One match binds. Several are **ambiguous** — never guessed — and the CLI
exits `1` with the sorted candidates on stderr. No match is **unknown**, and
the did-you-mean candidates (also sorted) come from the adaptive name/id
suggestion policy in `phero-diagnostics`.

Both resolutions are **indexed, never scanned**: exact ids, exact
`(kind, name)` pairs, every proper `.`-suffix of every node name, and the
adjacency views are built once per artifact (each name with `d` `.`-segments
contributes at most `d - 1` borrowed suffix keys), so one reference costs
`O(log n + matches)` map work and a lookup never walks the node table — the
property the v0.6 MCP server and Studio rely on over 10k+ node artifacts.

### Result envelopes

Every answer is one JSON envelope: `formatVersion`
(`GRAPH_QUERY_FORMAT_VERSION = 1`), the camelCase `query` name, the
parameters the query took (echoed), the `resolved` id, and `results` — always
an array, sorted by id (`list`) or by `(depth, id)` (the closures):

```json
{
  "formatVersion": 1,
  "query": "affectedBy",
  "reference": "capability:support/support.actor#Support.RaiseRefund",
  "resolved": "capability:support/support.actor#Support.RaiseRefund",
  "direction": "dependents",
  "results": [
    {
      "id": "capability:support/support.actor#Support.RaiseRefund",
      "kind": "capability",
      "name": "Support.RaiseRefund",
      "file": "support/support.actor",
      "application": "support/cli.ifml",
      "depth": 0
    },
    {
      "id": "serviceOperation:support/support.ddd#SupportDesk.desk.TicketService.raiseRefund",
      "kind": "serviceOperation",
      "name": "SupportDesk.desk.TicketService.raiseRefund",
      "file": "support/support.ddd",
      "application": "support/cli.ifml",
      "depth": 1,
      "parent": "capability:support/support.actor#Support.RaiseRefund",
      "via": "carries"
    }
  ]
}
```

- `node` results carry no `depth`/`parent`/`via` (they are not a closure);
  `--edges` adds an `edges` object grouping the node's incident edges by
  direction — `out` (edges with `from` = the node) and `in` (edges with `to` =
  the node), each sorted by the other endpoint, then the edge kind.
- `list` echoes only the filters it was given; no filter lists every node.
- Absent fields are omitted, never `null` — the same discipline as the
  artifact's own wire contract. An empty `--kinds` echoes nothing (it filters
  nothing).
- `affected-by` echoes `direction` (default `dependents`); `dependencies`
  pins the opposite direction and takes no flags.

### Direction: the two closures

`from` depends on / references / is owned by `to`, so `affected-by X` is the
**reverse** walk of that relation. The two ownership edges are the exception:
[`memberOf`](#edges-v1) and `contains` walk **forward**, because a member
changing changes its owner — the service, the module, the design
application, and the deployments that bind it are part of the impact answer.
Walking the reverse of `memberOf` would instead report every sibling
operation, which is the opposite of an impact answer.

`dependencies X` is the exact mirror: every other edge walks forward and the
two ownership edges walk back to the members.

**File nodes answer with the `imports` graph.** `affected-by
file:support/support.mox#support/support.mox` is the set of files that import it,
transitively; `dependencies` is the set it imports. The symbol walk never
reports nor expands a `file` node, so a cross-file import hop can never
smuggle a whole file's symbols into a symbol answer.

`--kinds` filters which nodes are **reported**; the walk still traverses
every intermediate node (`--kinds deployment` answers "which deployments are
affected" rather than stopping at the first non-deployment hop).

### Determinism

- BFS neighbours visit in lexicographic node-id order (then edge kind); the
  first discovery names the result's `parent` and `via`.
- Results sort by `(depth, id)` and are deduplicated — one record per node,
  at its smallest depth.
- `list` sorts by id; adjacency groups sort by the other endpoint, then the
  edge kind.
- The same artifact answers byte-identically across runs, and the
  deserialized artifact answers exactly like the in-memory model
  (`crates/phero-driver/tests/graph.rs` pins both).

The committed query goldens live under `tests/conformance/graph/queries/`
(`examples.node.*`, `examples.affected-by.*`), regenerated with
`PHERO_UPDATE_FIXTURES=1 cargo test -p phero-cli --test cli graph`.

## Cross-policy analytics

Five analytics answer the cross-policy questions the compiler's diagnostics
can only ask one file at a time (issue pherolang#246; the fifth,
`unreachable-requirement`, is pherolang#367). They run on the artifact
**alone** — no sources, no recompile — and answer in the same versioned
envelope as the structural queries:

```sh
pherolang graph query <graph.json|-> separation-of-duty [--pair A B] [--actor a] [--session human|agent] [--fail-on-findings] [--pretty]
pherolang graph query <graph.json|-> monotonicity [--actor a] [--fail-on-findings] [--pretty]
pherolang graph query <graph.json|-> dead-capabilities [--session human|agent] [--fail-on-findings] [--pretty]
pherolang graph query <graph.json|-> reachability --from-actor A --to Class.feature [--fail-on-findings] [--pretty]
pherolang graph query <graph.json|-> reachability --from-capability C --to Class.feature [--fail-on-findings] [--pretty]
pherolang graph query <graph.json|-> unreachable-requirement [--fail-on-findings] [--pretty]
```

Every parameter is echoed as the id it resolved to (`reference`-style suffix
resolution applies: `App.RaiseRefund`, `Note.internalNotes`). An
unresolvable reference, or one of the wrong kind, exits `1` with the sorted
candidates on stderr. `--fail-on-findings` prints the answer and exits `1`
only when a **definite** finding exists (see the table below).

### Shared terms

The analytics rederive the compiler's policy semantics from the artifact
(`crates/phero-driver/src/lower/actors.rs` is the reference; the artifact's
edges are the source):

| term | definition |
|---|---|
| `lineage(A)` | `A` plus every transitive `extends` ancestor (cycle-guarded) |
| `permits(A)` | every `permit` grant entry of any lineage member, plus every permit an inbound `delegates` edge hands a lineage member — delegation permits count for descendants (the `effective_permits` rule) |
| `forbids(A)` | the same walk for forbid entries (grants and inbound delegations) |
| `open(A)` | `permits(A) \ forbids(A)` |
| `unknown(A)` | any lineage member carries an `opaqueGrant` edge (a bare `cedar { … }` entry) |

A `delegates` edge never contributes a permit unless its effect is `permit`;
a `cedar` entry never contributes one at all. `when` guards are treated as
**satisfiable** (may-analysis): a guarded permit counts, and the tool never
claims a guard can never fire. The optional session filter narrows both
permits and forbids — an unmodified (`any`) entry applies to every session, a
restricted entry only to its own kind.

### The five analyses

**`separation-of-duty`** — default: every declared `never_both` (`excludes`)
pair per application; `--pair A B` asks the question for *any* pair,
declared or not, which is the cross-policy value (an SoD pair nobody
declared). A violation is an actor with **both** capabilities in `open(A)`.
Each result names the pair, `declared`, the `holders` of each side,
`violations[{actor, evidence[]}]` (the granting edges, as `<kind>
<capability>`), and `unknownActors[]` (actors whose opacity leaves the pair
undecidable and who are not already definite violations). A sparse
`cases[]` (CM3, issue [#427](https://github.com/yestechgroup/pherolang/issues/427))
names the application's cases whose work carries **both** sides — through a
`carries` edge from the case, from one of its plan items (a `requires:`
clause), or from an operation a plan item `executes` — the pair exercised
within one case, where a violation bites. A pair whose two
capabilities live in different applications has no shared policy scope and
produces no result.

**`monotonicity`** — for every actor `extends` edge `child → parent`:
`missing = open(parent) \ open(child)`, `dominates = missing.is_empty()`,
`strict = open(child) ⊋ open(parent)`, and `unknown` when either side carries
an opaque grant. A `forbid` on the child is the realistic gap ("Manager
extends Agent but cannot do what Agent can"). Results follow the artifact's
`extends`-edge order; class inheritance never appears. `--actor` restricts
the answer to that child.

**`dead-capabilities`** — each declared capability gets one of four outcomes,
in this precedence (a definite answer only when the artifact supports it):

| status | rule | finding |
|---|---|---|
| `alive` | an actor holds it in `open(A)` | no |
| `unknown` | no open holder, and some actor of the application has an `opaqueGrant` | no (uncertain) |
| `dead` | no open holder, at least one permit edge, and every permitting actor also forbids it | **yes** |
| `latent` | no permit edge at all — declared but ungranted (the compiler's word; never reported as dead) | no |

Results sort by capability id and carry `holders` (`alive`), `blockedBy`
(`dead`: the actors that permit and also forbid it), and `unknownActors`
(`unknown`), plus a sparse `carriedByCases` (CM3): the case and plan-item
nodes requiring the capability — the case work a dead capability strands.
`--session` refilters the grants.

**`reachability`** — can the authority of an actor (or one capability) reach a
target through the **domain object graph**? Starts are the classes on which a
capability the actor holds (`open`, every session kind) is `on`; with
`--from-capability` the starts are that capability's classes. The walk follows
`contains`, `refers`, and `opposite` **undirected** — they describe one object
graph, and connectivity is the question. A feature target reaches when its
owning class is reachable (a feature's owning class is only knowable from its
qualified name; the artifact has no `declares` edges). The result carries
`reachable`, the `starts`/`startClasses`, the destination class, and the
deterministic shortest witness `path[{node, edge?, feature?}]` (BFS, neighbours
in lexicographic id order; the `feature` is the traversed edge's object-graph
feature). Unreachable is the finding.

**`unreachable-requirement`** — is each stated requirement honored by
anything a user can actually reach? One result per `intent` node, sorted by
intent id. **Reachability for a requirement** is defined over deployment
routes:

- **Roots.** The application's `deployment` nodes. Nothing else starts a
  route — a flow, design, or case no deployment binds is not user-facing.
- **Forward edges** (from a reached node to its target): the deployment and
  binding families `deploys`, `bindsFlow`, `bindsDesign`, `connects`; the
  interaction family `navigates`, `refreshes`, `invokesAction`,
  `usesModule`, `binds`; the design family `designs`, `forwardsTo`, `composes`,
  `injects`, `triggers`, `owns`, `executes`, `invokesDecision`, `provides`;
  and the consequence family `carries`, `requires`, `emits`, `data`,
  `readsFeature`, `typeOf`, `contains`. A consequence-only chain counts: a
  reached operation honors the capability it carries, the event it emits,
  and the class it is typed by.
- **Membership, reversed.** A reached container reaches its members through
  their `memberOf` edges (a deployed application its components, a bound
  flow its views and actions, a bound module its services and their
  operations, an owned case its plan items, a class its features). A
  component that every deployment of its application leaves out (the
  `deploys` edge's `without`, pherolang#538) is never entered; one that any
  deployment runs is.
- **A view's own components.** The artifact carries no membership edge from
  a component (or nested container) to its view, so a reached `view` or
  `container` reaches the components and containers of the same file whose
  qualified name extends its own (`Inbox` → `Inbox.queue`) — the
  `reachability` analytic's feature-to-class naming rule.
- **Never walked.** Policy edges (`permits`, `forbids`, `on`, `extends`,
  `delegates`, `excludes`, `opaqueGrant`), `imports`, event plumbing
  (`publishes`, `subscribes`, `delivers`, `transports`, `triggeredBy`), the
  use-case `realizes` edge (a use case is not deployed), and the
  traceability edges themselves. `verifiedBy` targets are checks, not
  user-facing elements, so they never decide the answer.

An intent is `reachable` when a route reaches **at least one** element it
`expresses`; the result carries `elements` (every expressed element),
`reached` (the routed subset), and, when reachable, the deterministic
shortest witness `path[{node, edge?}]` from a deployment to the first reached
element (BFS, neighbours in lexicographic id order; `memberOf` names a
container-to-member step, `component` a view-to-component step). Four
outcomes, in this precedence:

| status | rule | finding |
|---|---|---|
| `unexpressed` | the intent has no `expresses` edge — the coverage pass's `X0009`/`X0011` finding, never this one | no |
| `unknown` | the application declares no `deployment`, so there is no route to judge against | no (uncertain) |
| `unreachable` | the application deploys, and no route reaches any expressed element | **yes** |
| `reachable` | a route reaches at least one expressed element | no |

The coverage pass's rules (`X0009`–`X0014`) are unchanged: an uncovered
intent (no element, or no check) is a different finding, on the warning
channel, from an unreachable one.

### Assumptions

- **Conservative may-analysis.** `when` guards are satisfiable; a definite
  finding is only reported when the artifact supports it, and opaque `cedar`
  entries make an actor `unknown` — never a definite yes or no.
- **Per application.** Capability names pool only inside one
  import-connected application; actors and the object graph never cross an
  application boundary. Unrelated applications in one artifact never
  cross-check (the #114/#128 rule).
- **Session kinds** filter grants, never manufacture authority: the default
  (no `--session`) asks over every session kind.
- **No cross-surface invention.** The analytics consume the artifact's
  edges and nothing else: an unresolved reference in the sources produced no
  edge, so it can never appear as evidence.
- **Requirement routes over-approximate.** `unreachable-requirement` walks
  every route family a deployment can plausibly expose, so a reachable
  answer is generous and the `unreachable` finding is definite: no edge in
  the artifact connects a deployment to any expressed element. Routes stay
  inside the intent's application; an application with no deployment is
  `unknown`, never a finding.

### Findings and the fixture

| query | finding |
|---|---|
| `separation-of-duty` | an actor holds both capabilities (declared or not) |
| `monotonicity` | a definite gap — `missing` non-empty and neither side opaque |
| `dead-capabilities` | the status is `dead` |
| `reachability` | the target class is unreachable |
| `unreachable-requirement` | the intent's status is `unreachable` |

The analytics' byte goldens (`tests/conformance/graph/queries/app.*`) come
from the self-contained fixture `tests/conformance/graph/` — `app.*` across
all ten surfaces plus the unrelated `other.*` application (an opaque
`cedar` policy). The fixture exercises every outcome: a declared pair with no
violation, an undeclared pair with one (inheritance), a monotonicity gap,
`alive`/`dead`/`latent`/`unknown` capabilities, a reachable and an
unreachable field, and a reachable (`GRAPH-001`) and an orphaned
(`GRAPH-002`) requirement. The fixture is in the CI format gate's globs
(`FIXTURE_FORMAT_GLOBS` in `scripts/ci-local.sh`), so its layout is
formatted like every other canonical model. The compiler's two
self-narrowing warnings for the fixture's permit-then-forbid pairs are
expected — the gap is the analytic's subject, so the fixture does not deny
warnings. Regenerate with:

```sh
PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test graph_analytics
PHERO_UPDATE_FIXTURES=1 cargo test -p phero-cli --test cli graph
```

### Validation

`pherolang artifact check` classifies a graph artifact by its `nodes` array —
a rule that must run **before** the deployment rule, because a graph also
carries an `applications` array. The checker validates the version gate, the
`applications`/`nodes`/`edges` shapes (non-empty ids and edge endpoints),
and the snake_case-key scan. The empty graph (`{"formatVersion":1}`) is
byte-identical to the block-less actor artifact and classifies as one — the
documented empty-form limitation shared by every standalone artifact.

## Union integrity

`phero_driver::check_integrity` (issue #114, register row **V12**) is the
cross-surface pass `pherolang check <dir>` hosts after the per-file checks: a
pure function over path-tagged artifact buckets
(`DddModel`/`ActorModel`/`EventModel`/`DeployModel`/`IfmlModel`/`CmmnModel`) that
publishes no artifact of its own. Every diagnostic is span-less (the wire
artifacts are span-free by contract) and tags the owning file; the code
table — messages, severities, help — is generated into
[DIAGNOSTICS.md](DIAGNOSTICS.md) (`driver.integrity`, `X0001`–`X0008` and
`X0015`–`X0017`;
`pherolang explain X0006` resolves one).

| code | check | severity |
|---|---|---|
| `X0001` | every `capability` clause on an operation/search names a declared capability | warning |
| `X0002` | every granted or delegated capability is carried by an operation/search | warning |
| `X0003` | every `emits` name is a declared event | error |
| `X0004` | every declared event is emitted by some service operation | error |
| `X0005` | every `.ifml` action binds to a service operation | error |
| `X0006` | that action binding is unambiguous | error |
| `X0007` | every `.evt` subscription consumer names a declared deploy component | error |
| `X0008` | every `.ifml` `requires:`/`roles:` name resolves against the actor layer | error |
| `X0015` | every field an emission payload binds is declared by the event | error |
| `X0016` | a case criterion the reference case lowering rejects — a `when` naming a plan item (pherolang#430; event and lifecycle on-parts lower through host-raised listeners since pherolang#452) | warning |
| `X0017` | every case role's `as` actor is declared by the application's actor layer (pherolang#430) | warning |

The two capability checks are **warnings since pherolang#128**: their joins
resolve at compile time with spans (`unknownCapability`; the actor engine's
`grantedCapabilityUncarried` for coverage), so this pass is their lint
channel for hosts that gather artifacts without compiling. Each check is
opt-in — it fires only when the counterpart surface is present in the union,
so a host compiling one surface never sees these diagnostics.

**Pools follow the application, not the directory.** The pass runs over one
import-connected application at a time (the same union-find relation as the
[graph's applications](#applications)): a `.mox` file is a bridge node,
`.uc` contributes no bucket (a `.cmmn` case feeds `X0016`/`X0017` and
bridges the applications its imports reach), and unrelated applications in
one checked tree never cross-check. The intent **coverage pass**
(`X0009`–`X0014`, issue #196) rides the same phase: the `.mox` domains,
`.dmn` decisions, and `.intent` artifacts feed it per application (see
[docs/INTENTS.md](INTENTS.md)); `.intent` files also contribute the graph's
`intent` nodes and traceability edges (#363). In the CLI's directory batch mode the
pass is phase 2 only — each successful file's artifact is retained, the
contributions cluster by import, and the capability lint stays unprinted for
files phase 1 already failed. The compile-time joins pool the same relation
from the project snapshot (`Project::sibling_actors`/`sibling_designs`/
`sibling_decisions`, built on `Project::application_of`, pherolang#249), and
the LSP pools it over its directory snapshot; an empty sibling set is
exactly the plain behavior.

Traps the checks encode: `agent` is a lexer keyword, never a bare `.ddd`
parameter name; a standalone `cedar { … }` grant serializes an empty
capability name (coverage skips it — verbatim policy, not a reference); and
action→operation binding is ASCII-case-insensitive (`ApproveRefund` ↔
`approveRefund`).

## Span tables

Every surface's navigation index lives in `phero_driver::navigation`
(`crates/phero-driver/src/navigation/`) behind one contract (`surface.rs`):
`IndexedDefinition`, `IndexedReference`, `ReferenceContext`, and the
`SurfaceLookup` answer type. Each builder is a pure function of source text
that returns an **empty index, never a panic**, on a source that does not
parse.

- `.mox`'s own `NavigationIndex` moved verbatim into `mox.rs`; its behavior
  is **frozen** — the existing suites are the oracle.
- The seven artifact surfaces implement `SurfaceIndex` with
  `actors_index`/`ddd_index`/`evt_index`/`deploy_index`/`uc_index`/
  `cmmn_index`/`dmn_index`, `.intent` adds `intents_index`, and `.mox` and
  `.ifml` project through `mox_index`/`ifml_surface` (below), and `.rosetta`
  adds `rune_index` (RN14), completing the eleven.
- Definitions are the graph's `(kind, name)` node keys, derived through
  `graph::ids` — the one naming source (`ids.rs` is `pub(crate)` for exactly
  this, and the emitters share `deploy_component_name`, `deployment_name`,
  `case_role_name`, `case_file_item_name`, `plan_item_name`,
  `decision_model_name`, `dmn_element_name`).
- `evt_index(source, file)` and `dmn_index(source, file)` take the document
  path because their model prefix is the file stem when the artifact
  declares none; `ddd_index` returns empty for a source with no
  `application` (the graph's stem fallback is a path fact the index cannot
  know), and `cmmn_index`/`dmn_index` skip a nameless recovered declaration
  (it cannot key a node). A fragment's index is built with
  `ddd_index_with_application(source, Some(root_name))`; without a supplied
  root name it stays empty rather than guessing the application.
- References carry `target_kinds` hints only — the name as written plus the
  kinds it may denote. Binding is the graph index's job, never the syntax
  layer's (the per-surface reference tables are in [the LSP
  contract](#the-lsp-contract)).
- The builders needed name spans the artifact surfaces' ASTs did not carry:
  `.uc` (`UcDecl`/`UcParticipant`/`UcStep` name+type+operation spans,
  `UcStep.requires` now a `Vec<Name>`), `.cmmn` (case/role/case-file
  item/plan item names, the `performer` role name, the `execute`/`invokes`
  mentions, the on-part source), `.deploy`
  (`DeployBindingDecl.reference_span`, the string's contents inside the
  quotes), and `.ddd` (`DddCaseRef.path_span`, the `case "<path>";`
  member's path inside the quotes — pherolang#454). All additive fields — no
  format or golden change.
- `rune_index(source)` runs over the parser's recovered AST and recovers
  each name span as the identifier token inside its node's span, by binary
  search over the sorted token table. Its definitions mirror the graph's
  Rune nodes through `ids::rune_element_kind` and `ids::rune_name`; its
  references are attribute type calls (`rune-attribute-type`), `extends`
  (`rune-extends`) and annotation uses (`rune-annotation`).
- `.mox` and `.ifml` keep their richer tables (`NavigationIndex`: typed
  reference targets, `DefId`s, `opposite` ends; `IfmlIndex`: module uses,
  nested interaction sites) as their reference and outline source.
  `navigation::mox_index` projects the `.mox` model's graph nodes (classes,
  interfaces-as-class, registers, enums, datatypes, features, operations,
  and the inline `actors` block's actors/capabilities — enum literals and
  vocabularies stay `NavigationIndex`-only), and
  `navigation::ifml_surface(model, index)` projects a compilation's
  entry-file declarations (module/view/container/component
  paths/action/command; the `flow` node has no written site).

**The anti-drift gate** is
`every_indexed_definition_maps_to_exactly_one_graph_node` plus
`span_slices_equal_the_written_name` in
`crates/phero-driver/tests/navigation.rs`, over **all eleven** indexed surfaces: the ten of the
`examples/support/support.*` stack (plus
`tests/conformance/models/actors.mox` for inline actors and the two
conformance designs), and `.rosetta` through
`examples/pricing/pricing.rosetta` and `tests/conformance/rune-import/basic.rosetta`
(15 rows). Exactly three node kinds are excluded, each naming a
fact a source-only index cannot know: the `file` node (a display path), the
`.ifml` `flow` node (the file stem), and the `.deploy` `platformCapability`
node (one word of the driver's closed target vocabulary — see [platform
capabilities](#platform-capabilities-pherolang262)). Transitions are the one
composite node key, so the span test skips the `->`; `.ifml` spans are the
quoted string token. A `.ddd` `case "<path>";` member is a reference, not a
definition: `every_case_member_maps_to_the_owned_case_node` pins that its
path names exactly one case node, owned from a design module by one `owns`
edge (pherolang#454). The unit-test fixture is the self-contained
`tests/conformance/graph/app.*` application
(`navigation/test_support::fixture_graph`, compiled once).

## The LSP contract

The artifact and the editor share **one node table**: every spanned
`SurfaceIndex` definition's `(kind, name)` is the graph builder's node
key, pinned by the anti-drift test in
`crates/phero-driver/tests/navigation.rs`. Spans are per surface; resolution
is the graph's.

Semantic tokens come from the same highlighter taxonomy. `phero-lsp` builds
them from `phero_highlight::highlight` over the open document — the same
`HighlightSpan` stream the CLI JSON/HTML and the generated editor grammars
derive from, never a second mapping — and serves a stable, standard-only
legend with full-token responses; comments, strings, numbers, and keywords
arrive lexically, and declarations, references, types, functions, and
namespaces semantically
([contract](HIGHLIGHTING.md#lsp-semantic-tokens)). Hover keeps a
graph/navigation node's facts and appends a provenance footer naming the
surface, the file, and the surface's documentation link. An unresolved
reference still yields no hover and no location: the artifact's
"unresolved ⇒ no edge" discipline, applied to the editor.

Hover also carries facts the graph's edges do not (ST7). Each fact is read
from an artifact the snapshot already compiled, never from a second
inference:

- A `.mox` operation or derived feature shows its `expr` body as a fenced
  block.
- A class shows the invariants its designs declare, each with the design
  file. A feature shows the invariants that name it (bare or as
  `self.<feature>`).
- A `.ddd` operation shows its `when` guard and its resolved `throws` set
  with each error's scope. The prelude errors (`NotFound`, `Conflict`) have
  no graph node, so this set comes from the artifact's resolved error
  references, not from `throws` edges. `phero_driver::graph::facts` reads
  these facts, keyed through `graph::ids`.
- A coded diagnostic under the cursor appends its `pherolang explain`
  entry (title, severity, meaning, fix) after a rule. The diagnostic is the
  one last published for the document. Without a symbol hover, the entry is
  the whole hover. A driver diagnostic publishes the registered numeric code
  its message leads with (`E0209 …`) as its LSP `code`, with the
  documentation link; the message text is the CLI's. The payload codes
  (`unknownCapability`, …) keep their name and their `data`.
- A diagnostic that suggests a name publishes it as
  `data: {"rename": {"from": …, "to": …}}`, and a code-action request that
  echoes the diagnostic gets a ``Rename to `<name>` `` quick fix. The edit
  covers the one whole-word occurrence of `from` inside the diagnostic's
  range in the current text; there is no fix when the word is gone, occurs
  twice, or when `to` is a keyword that needs `^`.

Type inlay hints are **off by default**. A client opts in with the
initialization option `{"inlayHints": true}` (or
`{"inlayHints": {"types": true}}`); only then is the capability advertised.
A hint shows the resolved type of a subexpression of a `when` guard, an
invariant, or a `.mox` `expr` body. The driver records these types while it
type-checks the document (`phero_driver::expression_types`, a thread-local
recorder that is off outside the request), and the LSP keeps a hint only
where the document's text at the span is the recorded text. Each end
position gets one hint, from the innermost expression there; literals get
none.

Two requests beyond the LSP serve the Studio's inspector panels (ADR 0015,
S9). Every host registers them through `phero_lsp::service`.

- `phero/impact` takes `{ textDocument, position }` and answers `{ envelope,
  locations }`. `envelope` is the `affected-by` query envelope for the node
  under the cursor, resolved as hover resolves it. `locations` maps each
  node id the span tables cover to its landing location.
- `phero/generated` takes `{ textDocument, position?, class? }`. It answers
  `{ domain, class, classes, outputs[] }` for a domain class. Each output is
  `{ backend, file, text, error? }`, the class's part of one backend's file.

Both answer `null` when the cursor names nothing they cover
(`crates/phero-lsp/src/server/studio.rs`).

Dispatch is by URI extension through the shared surface identity (`surface_for`,
`crates/phero-lsp/src/server/mod.rs`): `.mox` drives the salsa session and its
own `NavigationIndex`, `.ifml` the phero-ifml one-shot compile (resolver +
typed checker) *and* its own outline/hover, and **every other surface**
(`.ddd`, `.actor`, `.evt`, `.deploy`, `.uc`, `.cmmn`, `.dmn`, `.intent`,
`.rosetta`) navigates through the graph snapshot
[below](#one-snapshot-one-index).

**`.rosetta` (RN15).** A Rune file compiles in the snapshot with its pool
(the file plus `workspace_imports::rosetta_candidates`, an open buffer
winning over disk) and the namespace closure it imports; the memo key hashes
every pool file. Its diagnostics are that compile's own while the document is
open, merged with the `import rune` diagnostics importing `.mox` files route
to it (an unopened file publishes the routed set alone). A `.mox` and the
Rune files its `import rune` read are one application, so the lowered class
hovers its Rune source (`lowersFrom`). What the graph does not carry is the
resolver's: completion (annotation names and attributes inside `[`, attribute
types, `displayName`, top-level keywords) and the hover of a built-in
library reference, which has no node and no location. A Rune rename name has
the Rune shape and is no Rune or Rust keyword; attribute and enum-value
renames are refused (their uses are not indexed). Pool files outside the
document's directory still resolve, but have no locations.

**Positions.** The server negotiates the encoding once, in `initialize`:
UTF-8 when the client lists it in `general.positionEncodings`, else the
protocol's UTF-16, for every surface (`crate::position::PositionMap`, the one
position layer; the semantic-token columns count the same unit). Text sync is
incremental: ranged edits apply in order, each against the text the previous
one left.

The server classifies open documents and directory siblings through the same
shared surface identity the CLI uses (`phero_parser::Surface`, re-exported as
`phero_driver::SurfaceKind`; the server's `DocumentSurface` classifier only
adds the "not a Phero Lang surface" case); the span tables live in
`phero_driver::navigation` (`crates/phero-driver/src/navigation/`): one
builder per surface, a pure function of source text that yields an empty
index (never a panic) on a source that does not parse. The graph's node
names are derived by the builder's own helpers (`graph::ids`), and the
indexes call the same helpers — a naming rule is written once.

| surface | builder | definitions (the graph's nodes) |
|---|---|---|
| `.actor` | `navigation::actors_index` | `actor`, `capability` — `<Block>.<Name>` |
| `.ddd` | `navigation::ddd_index` for a root; `ddd_index_with_application(source, Some(root))` for a fragment | `designApplication`, `module`, `service`, `serviceOperation`, `repository`, `repositoryOperation`, `search`, `dto`, `stateMachine`, `transition`, `error` (a fragment carries no `designApplication` definition of its own; child-scoped aggregate operations are `serviceOperation`s; a projection/standalone DTO's boundary is a `dto`, a mirror DTO's is its source `class`; an error's node is application- or module-qualified) |
| `.evt` | `navigation::evt_index` (takes the document path: the model prefix is the file stem) | `event`, `channel`, `subscription` — `<Model>.<Name>` |
| `.deploy` | `navigation::deploy_index` | `deployApplication` (`<App>`), `deployComponent` (`<App>.<Component>`), `deployProfile` (`<Profile>`), `deployment` (`<App>.<Deployment>`) |
| `.uc` | `navigation::uc_index` | `useCase` (`<UseCase>` — the artifact carries no model prefix) |
| `.cmmn` | `navigation::cmmn_index` | `case` (`<Case>`), `caseRole`/`caseFileItem`/`planItem` (`<Case>.<Name>`; a stage's nested items are plan items too — the artifact's plan is a flat graph) |
| `.dmn` | `navigation::dmn_index` (takes the document path: the model prefix is the declared `decision_model <name>`, else the file stem) | `decisionModel` (`<Model>`), `inputData`/`knowledgeSource`/`bkm`/`decision`/`decisionService` (`<Model>.<Name>`) |
| `.mox` | `navigation::mox_index` — the graph-node projection of the same parsed model `NavigationIndex` spans | `class` (interfaces and registers included), `enum`, `datatype`, `feature`, `operation`, plus the inline `actors` block's `actor`/`capability` (`<Block>.<Name>`) |
| `.ifml` | `navigation::ifml_surface` — the projection of a compilation's `IfmlIndex` | `module`, `view`, `container`, `component`, `action`, `command` (declaration paths; entry file only) |
| `.rosetta` | `navigation::rune_index` — over the parser's recovered AST, name spans recovered from the token table | `runeNamespace`, `runeType`, `runeEnum`, `runeEnumValue`, `runeAttribute`, `runeFunction`, `runeRule`, `runeAnnotation` (`<namespace>.<Name>`, members `<namespace>.<Element>.<member>`) |

`.mox` and `.ifml` keep their richer own span tables: `NavigationIndex`
(typed reference targets, `DefId`s, `opposite` ends) and `IfmlIndex`
(module uses, nested interaction sites) remain each surface's reference
source and document-symbol walker — the shared projection is the same source
table, keyed by the graph's node keys.

Three node kinds are the documented exclusion from the equality: one `file`
node per compiled file (its name is the display path, a host fact a
source-only index cannot know), one `flow` node per `.ifml` file (its name is
the file stem — the same host fact), and one `platformCapability` node per
application and closed-vocabulary word (its name is a driver table entry, not
a declaration — [platform capabilities](#platform-capabilities-pherolang262)).
Every other node has exactly one spanned definition site.

Each `IndexedReference` carries the name **as written** and a
`target_kinds` hint — the node kinds the mention may denote — plus a
`ReferenceContext` naming the grammatical position. A name-based
`references_to(kind, name)` prefilter matches exact and last-segment
spellings; binding (application scope, `base` qualification, ambiguity,
cross-surface pooling) stays the graph index's job, never the syntax
layer's.

| surface | references (`target_kinds`) |
|---|---|
| `.actor` | `capability … on <Class>` → `class`; grant/delegation capability names → `capability`; grant actors, `extends`, delegation `from`/`to` → `actor`; `never_both` names → `capability`; delegation `purpose` → none yet (indexed, never bound) |
| `.ddd` | operation/search `capability X` → `capability`; `invokes` / `inject decision` → `decision`, `decisionService`; `emits` → `event`; `inject <Repo>` / body receiver → `repository`; design, DTO-projection source, and search class names → `class`; `=> Repo.op` → `repositoryOperation`, `serviceOperation`; machine `via` triggers and operation `transition` bindings → `transition`; machine state field → `feature`; machine state enum → `enum`; a service/repository operation's `throws <Error>` entries → `error` (the `throws` reference context) |
| `.evt` | subscription `consumer` → `deployComponent`; subscription `events` and channel `publishes` → `event`; event field types → `class`, `enum`, `datatype` |
| `.deploy` | `design "<path>#<Module>"` → `module`, `designApplication` (the mention is the module suffix when written, else the path as written); `flow "<path>[#<Module>]"` → `flow`; component `requires` names → `platformCapability` (the vocabulary word's node; definitions land on the word's first mention); `connects a -> b` → `deployComponent`; `deployment … for <App>` → `deployApplication`; `use <Profile>` → `deployProfile`; a deployment's `without a, b` → `deployComponent` |
| `.uc` | `subject`/actor `: <type>` → `class`; a bare (untyped) actor's name → `actor`; `realizes Service.operation` and a step's `: <operation>` → `serviceOperation`, `useCase`; step `requires [ … ]` → `capability`; a message's `of <type>` payload → `class`, `enum`, `datatype`, `event` (the surface types payloads with a bare reference — class-vs-event is a resolution fact) |
| `.cmmn` | case-file item type → `class`, `enum`, `datatype`; `role … as <Actor>` → `actor`; `execute Service.operation` → `serviceOperation`; `invokes Model.Service` → `decisionService`, `decision`; `performer: <role>` → `caseRole`; a criterion's dotted `on <part>` → `planItem`, `caseFileItem` and a bare one → `event` (the compile's rule 9); a decision task's `inputs`/`outputs` → `caseFileItem`; a stage's `children` → `planItem` |
| `.dmn` | input types → `class`, `enum`, `datatype`; BKM parameter/output types and decision output types (the `ReturnType` contexts) → `class`, `enum`, `datatype`; `logic invoke <model>` → `bkm`; `emits` → `event`; information/knowledge/authority requirement names (both ends) → `decision`, `bkm`, `knowledgeSource`; decision-service `inputs` → `inputData`, `outputs` → `decision`, `encapsulates` → `decision`, `bkm`; a view's `show` names → `decision`, `bkm`, `knowledgeSource`, `inputData`, `decisionService` |
| `.mox` | none in the projection — `.mox` mentions carry typed `Reference` targets inside `NavigationIndex` |
| `.ifml` | `use "…"` → `module`; `navigate("…")` → `view`, `container`, `component`; `refresh("…")` → `container`, `component`; `action("…")` → `action`; a view's `requires:` → `capability` and `roles:` → `actor` (the checker's own split); a component's `data:` → `class` |
| `.rosetta` | attribute, alias, function and rule type calls → `runeType`, `runeEnum`; a type's `extends` → `runeType`, an enum's → `runeEnum`; `[<annotation> …]` → `runeAnnotation` (each span is the written name's last segment) |

Every reference context above has its own `ReferenceContext` spelling
(hover text and LSP dispatch), and a reference site is only a *hint*: the
graph index decides the binding.

### One snapshot, one index

The server answers every navigation capability from one **graph snapshot**
(`crates/phero-lsp/src/server/graph.rs`): the compiled artifacts of the open
document, its open-document siblings, and the disk siblings of its
**directory**, fed to `phero_driver::graph::build`; plus each participating
file's spanned index. Resolution is the graph index's (`GraphIndex`),
locations are the span tables'. A reference whose target the graph cannot
resolve yields **no location** — never an error, never a guess: the
artifact's "unresolved ⇒ no edge" discipline applied to the editor.

**A declaration can live in a different file than its node.** A `.ddd`
fragment's declarations are merged into its root's artifact, so the graph
attributes those nodes to the **root** file (DD8). A definition search
therefore looks in the node's file first, then every file of the node's own
application, then the rest of the snapshot — declaration names are unique
app-wide, so the first match is the declaration. A fragment's span index is
built with the root's application name (`ddd_index_with_application`), and
the snapshot supplies the same fragment file inputs the CLI's `graph build`
does (file node + `applications[].files` membership), so a reference written
in a fragment and a reference written in the root both land on the file that
spells the target.

**Snapshot scope.** One directory: the open document's own. Candidates are
every supported surface file there (a formatter-golden `X.fmt.<ext>` is
skipped) plus every **open** document that lives there. An open buffer wins
over its disk copy — editing an imported sibling refreshes cross-surface
navigation without a save. A sibling that does not compile contributes
nothing (its own editor shows its diagnostics); the rest of the snapshot is
unaffected. The snapshot is cached per directory and the set of open
`(uri, version)` inputs, and invalidated on every open, change, and close.
The scope is the directory, not a project root: a tree that spreads one
application across directories resolves within the opened file's directory
only.

**Incremental invalidation (pherolang#254).** A snapshot rebuild recompiles
only the candidates whose **content key** moved; every other file's
compiled artifact and spanned index are reused from a per-file memo
(`GraphMemo` in `crates/phero-lsp/src/server/graph.rs`). The key is a hash of
the file's own text plus the **open-or-disk text of every import it
resolves** (`resolved_imports`, plus a `.mox` file's `import
schema` paths and, for `import rune`, every rosetta file of the discovered
pool the compile reads — none of them application edges, pherolang#398) — so one
keystroke recompiles the edited file and the files importing it, never the
rest of the directory, and a `.ddd` whose imported `.mox` changed
recompiles even with its own text untouched. A `didChange` that only bumps
the version recompiles nothing. Content was chosen over `(version, mtime)`
because open buffers have no mtime and only content tells a dependant that
an imported domain moved; the hasher is the std `DefaultHasher` (process
local, no stability promise outside one server run). The memo is bounded by
the directory's candidate set: entries whose path is no longer a candidate
(a file deleted from the directory) are pruned on the next build, and the
directory listing itself is re-read per build — no filesystem watcher, so
an external edit to an unopened sibling is still picked up on the next
open/change/close. A file that does not compile is memoized as such (no
artifact, its diagnostics kept) and retried when its key moves.

**Diagnostics.** Diagnostics stay per surface: `.mox` and `.ifml` publish
from their own compile pipelines, `.ddd`/`.actor`/`.dmn` from their compiles
with the sibling-artifact joins, and `.evt`/`.deploy`/`.uc`/`.cmmn` — whose
only compile is this snapshot's — from the memoized entry's own-file
diagnostics (pherolang#255). Publishing therefore adds **no compile**: a
same-text change re-publishes the stored set and compiles nothing. A
document with no directory (a non-file URI) has no snapshot and publishes
nothing rather than a bogus empty set; a clean document publishes an empty
set, which clears its stale diagnostics.

**The resolution rule.** A reference binds by `(kind, name)`, restricted to
the hint's node kinds and to the referring file's application (a name
declared in another application is never a binding). The spellings are tried
in the compiler's order — exact name, written `.`-suffix
(`TicketService.raiseRefund`), the written name minus its leading alias
(`<alias>.Service.operation`), last segment (`RaiseRefund`). One match binds;
several are ambiguous and the editor answers "no location"
(`GraphIndex::resolve_in`; ambiguity is not a location).

**Application pooling.** The `.ddd` capability and `.ddd` decision joins
pool the open document's import-connected application
(pherolang#249) *inside* its directory snapshot:
`crates/phero-lsp/src/server/pipeline.rs` builds `ApplicationFile`s from the
directory candidates' resolved imports and filters them through
`phero_driver::applications`, mirroring `graph.rs::resolved_imports`. Open
documents win over their disk copies and a non-compiling sibling contributes
nothing.

### Definition targets

One row per surface and grammatical position. Every row names the test that
proves it in `crates/phero-lsp/src/server/tests/graph.rs` (the **Test** column);
the `definition_matrix_names_the_tests_that_cover_it` test reads this table
and fails when a row and its test drift apart.

| From (surface) | At | To | Test |
|---|---|---|---|
| `.actor` | `capability <X> on <Class>` | `.mox` class | `actor_capability_class_definition_lands_on_the_mox_name` |
| `.actor` | grant/delegation capability names | capability declaration (same file / sibling `.actor` / inline `.mox` block) | `actor_grant_entry_definition_lands_on_the_capability` |
| `.actor` | `extends`, delegation `from`/`to` | actor | `actor_extends_definition_lands_on_the_parent_actor`, `actor_delegation_from_definition_lands_on_the_actor`, `actor_delegation_to_definition_lands_on_the_agent` |
| `.actor` | `never_both` names | capability | `actor_never_both_definition_lands_on_the_capability` |
| `.ddd` | operation/search `capability X` | `.actor` capability | `ddd_capability_definition_lands_on_the_actor_capability` |
| `.ddd` | `invokes D`, `inject decision D` | `.dmn` decision / decision service | `ddd_invokes_definition_lands_on_the_dmn_service` |
| `.ddd` | operation `emits E` | `.evt` event | `ddd_emits_definition_lands_on_the_evt_event` |
| `.ddd` | `inject Repo`, body receiver | same-file repository | `ddd_injected_repository_definition_lands_on_the_repository` |
| `.ddd` | `entity C`, class references | `.mox` class | `ddd_entity_definition_lands_on_the_mox_class` |
| `.ddd` | machine `on` field / state enum | `.mox` feature / enum (the `via <Trigger>` row has no source-side node: the graph encodes the trigger as an operation → `transition` `triggers` edge) | `ddd_machine_field_definition_lands_on_the_mox_feature`, `ddd_machine_state_enum_definition_lands_on_the_mox_enum` |
| `.ddd` | delegated operation `=> Repo.op` | `repositoryOperation` (the `forwardsTo` edge's target) | `ddd_delegation_forward_definition_lands_on_the_repository_operation` |
| `.ddd` | module member `case "<path>";` | the `case` the named `.cmmn` file declares — the path resolves relative to the declaring file, never by name; a file declaring several cases binds nothing (pherolang#454). Hover on the case names its owner (`owned by`, the `owns` edge) | `ddd_case_member_definition_lands_on_the_owned_case` |
| `.evt` | subscription `consumer C` | `.deploy` component | `evt_consumer_definition_lands_on_the_deploy_component` |
| `.evt` | `publishes` / `events` names, field types | event / domain type | `evt_field_type_definition_lands_on_the_mox_enum` |
| `.ifml` | `requires:` / `roles:` | capability / actor | `ifml_requires_definition_lands_on_the_capability`, `ifml_roles_definition_lands_on_the_actor` |
| `.ifml` | `action("A")` | the `.ddd` operation its `binds` edge names (else the `.ifml` action) | `ifml_action_definition_lands_on_the_ddd_operation` |
| `.ifml` | `data:` | `.mox` class | `ifml_data_definition_lands_on_the_mox_class` |
| `.ifml` | `navigate` / `refresh` targets | view / container / component | `ifml_navigate_definition_lands_on_the_view`, `ifml_refresh_definition_lands_on_the_component` |
| `.deploy` | `design "<path>#<Module>"` | `.ddd` module | `deploy_binding_definition_lands_on_the_ddd_module` |
| `.deploy` | `connects a -> b` | component | `deploy_connection_definition_lands_on_the_component` |
| `.deploy` | deployment `without a, b` | component | `deploy_without_definition_lands_on_the_component` |
| `.deploy` | `flow "<path>"` | the `.ifml` flow node has no written declaration site (the `file`-node exclusion, above) — no location | `deploy_flow_binding_has_no_definition_site` |
| `.deploy` | `requires` | `platformCapability` — the closed vocabulary has no declaration site, so the location is the word's first written `requires` mention (the anchor) | `deploy_requires_definition_lands_on_the_first_mention` |
| `.deploy` | `use <Profile>` / `for <App>` | profile, deployment application | `deploy_profile_use_definition_lands_on_the_profile`, `deploy_for_definition_lands_on_the_application` |
| `.uc` | `realizes`, step `: <operation>` | `.ddd` service operation | `uc_realizes_definition_lands_on_the_ddd_operation` |
| `.uc` | subject/participant types, policy participants | `.mox` class / `.actor` actor | `uc_subject_type_definition_lands_on_the_mox_class`, `uc_policy_actor_definition_lands_on_the_actor` |
| `.uc` | step `requires`, event payloads | capability / event | `uc_step_requires_definition_lands_on_the_capability`, `uc_message_payload_definition_lands_on_the_evt_event` |
| `.cmmn` | service task `execute` | `.ddd` service operation | `cmmn_execute_definition_lands_on_the_ddd_operation` |
| `.cmmn` | decision task `invokes` | `.dmn` decision service | `cmmn_invokes_definition_lands_on_the_decision_service` |
| `.cmmn` | role `as <Actor>`, case-file item types | `.actor` actor / domain type | `cmmn_role_definition_lands_on_the_actor`, `cmmn_case_file_item_type_definition_lands_on_the_mox_class` |
| `.dmn` | requirement edges (information / knowledge / authority), `invoke` | decision / BKM / knowledge source | `dmn_requirement_information_definition_lands_on_the_decision`, `dmn_requirement_knowledge_definition_lands_on_the_bkm`, `dmn_requirement_authority_definition_lands_on_the_knowledge_source`, `dmn_logic_invoke_definition_lands_on_the_bkm` |
| `.dmn` | `emits`, io types | `.evt` event / domain type | `dmn_emits_definition_lands_on_the_evt_event`, `dmn_input_type_definition_lands_on_the_mox_class` |
| `.mox` | inline `actors` grant/`extends`/`never_both` names | same-file capability / actor (the `.mox` navigation index) | `mox_inline_actor_grant_definition_lands_on_the_capability` |
| `.rosetta` | attribute type | `runeType` / `runeEnum` (bare names bind uniquely within the application) | `rune_attribute_type_definition_lands_on_the_type`, `rune_attribute_type_definition_lands_on_the_enum` |
| `.rosetta` | `extends <Super>` | super type | `rune_extends_definition_lands_on_the_super_type` |
| `.rosetta` | `[<annotation> …]` | `runeAnnotation` | `rune_annotation_definition_lands_on_the_annotation` |
| `.rosetta` | a built-in type (`int`, `string`, …) | the built-in library has no file — no location (hover still describes it) | `rune_builtin_reference_has_no_definition_site` |

### Rename ownership

Rename is enabled for **declaration-owned** names, and only in the document
that declares them: a `.ddd` `capability` clause naming a `.actor`
capability is *not* renamed from the `.ddd` document. The refusal is an
explicit `invalid_params` message naming the owning file
(`cannot rename capability 'App.RaiseRefund': it is declared in app.actor;
open that file to rename it`), so the client's status bar says
where to go. Declaration-owned renames edit the declaration plus every
reference **in that document** that the graph binds to it; `.ifml`'s
free-string names (modules, views) keep their cross-file rename, and `.mox`
keeps its navigation-index rename (same file).

A `platformCapability` is refused outright (issue pherolang#262): it is one
word of the closed `.deploy` vocabulary, so a rename could only produce an
unknown-capability compile error — `cannot rename platformCapability
'longRunningProcess': it is part of the closed deploy capability
vocabulary`.

### Hover and document symbols

Hover is the graph node's facts: a capability's class and its grant holders,
an actor's parents and grants, an event's payload fields and its
publishers/subscribers/emitters, an action's bound operation, a service
operation's carried capabilities/decisions/events, a deploy component's
design/flow bindings, and a platform capability's providing targets plus the
components that require it. Document symbols are the file's spanned definitions
(one symbol per declaration) for every artifact surface; `.mox` keeps its
richer outline (enum literals included) and `.ifml` its outline with module
`use` sites nested under their declarations.
