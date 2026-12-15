# The .mox language reference

> **Learning the language?** Start with the [domain models
> guide](guide/mox/overview.md): overview, tutorial, how-tos, and reference,
> written for people using the language. This page is the engineering
> contract.

Phero Lang compiles `.mox` modeling sources (inspired by [Eclipse Xcore]) into
a resolved **Core IR** artifact, from which backends generate Rust models, JSON
Schemas, and canonical instance JSON. This document is the normative language
reference; the `pherolang` CLI and crate docs cover implementation.

**Grammar authority.** The normative EBNF for every Phero Lang surface lives
exactly once, in the parser module docs
(`crates/phero-syntax/src/parser/mod.rs`, rendered as
[`phero_syntax::parser`](https://docs.rs/phero-syntax/latest/phero_syntax/parser/) —
sections: *`.mox` model sources*, *the shared `actors_block`*, *`.actor`
policy files*, *`.ddd` design sources*, *`.evt` event-contract sources*,
*`.deploy` deployment sources*, *`.uc` use case sources*, and *`.cmmn`
case management sources*).
The sections below link to it
instead of restating the grammar; when this page and the parser disagree,
the parser wins. The `.ifml` surface's authority is the EBNF in
`crates/phero-ifml/src/parser/mod.rs` (see [docs/IFML.md](IFML.md)); the
expression language is normative in [`docs/EXPRESSIONS.md`](EXPRESSIONS.md).

[Eclipse Xcore]: https://eclipse.dev/Xtext/documentation/305_xbase.html

## Lexical rules

- **Comments**: `//` to end of line, `/* ... */` block comments. Preserved
  verbatim by `pherolang fmt`.
- **Doc comments**: `///` line comments and `/** ... */` block comments on
  their own lines directly above the `package` declaration, a declaration,
  feature, or enum literal become that element's **description**. Contiguous
  `///` lines join into one description separated by newlines (markdown
  source stays line-shaped); a blank line or an intervening
  non-doc comment detaches the run. Descriptions are carried in the IR and
  surface as `description` keywords in generated JSON Schema and as doc
  comments in generated code (the package description is carried in the IR
  only). The `.ddd` surface joins doc runs identically (see `docs/DDD.md`).
- **Strings**: double-quoted with `\"` and `\\` escapes.
- **Integers**: decimal, optional leading `-`.
- **Identifiers**: `[A-Za-z_][A-Za-z0-9_]*`. Any keyword can be escaped with a
  leading `^` (`^class` is an identifier).
- **Keywords**: `package annotation as class extends interface enum type wraps
  opaque contains refers container opposite op derived true false vocabulary
  from version key facet actors actor agent capability grant permit forbid
  when obligation on never_both delegation purpose cedar import`. Contextual
  words usable as plain identifiers: `id readonly get set String int ... date`
  — among them `schema`, which is special only directly after an `import`
  keyword of a `.mox` file (see
  [Importing JSON Schema types](#importing-json-schema-types)),
  and `rune` (with its `sigil` alias), special in the same position (see
  [Importing Rune models](#importing-rune-models)), and `to`, which is
  special only on a delegation's `to` line, and `human`, which is special
  only in a grant or delegation effect entry's session-kind modifier
  position (see [Session kinds](#session-kinds)).

## Model structure

A file holds one package and any number of declarations. The full EBNF —
`model`, `package_decl`, `annotation_decl`, `import_schema_decl`,
`import_rune_decl`, and every declaration form below — lives in the parser
module docs under [*`.mox` model
sources*](https://docs.rs/phero-syntax/latest/phero_syntax/parser/index.html);
the sections that follow keep the language-level rules.

`doc` marks the optional doc-comment run described under Lexical rules; it
becomes the package's `description` in the Core IR.

`annotation_decl` attaches a package-level annotation: `annotation "<source>"`
with an optional `as <name>` target. The source string and (empty) details
map are carried on the package as `Annotation { source, details }` in the
Core IR; the `as <name>` target is currently parsed but **not** persisted —
it is reserved for future per-declaration attachment. Annotations are
top-level only: they cannot appear inside class, enum, datatype, or actors
bodies.

### Inline actors blocks

A `.mox` model may declare `actors` blocks alongside its classes, enums, and
vocabularies — the block grammar is the shared `actors_block` production of
the parser module docs, identical to the one in
[.actor files](#actor-policy-files-actor) (`actor`/`agent` with `extends`,
`capability <name> on <type_ref>`, `purpose`, `grant` with `permit`/`forbid`
entries with optional session-kind modifiers (see
[Session kinds](#session-kinds)), `when` conditions, obligations, `cedar`
bodies, `delegation`, `never_both`). Each block lands on its declaring
package as an `ActorsDef` in the Core IR (`Package.actors`).

Blocks compile and validate exactly like the standalone surface: one block
per name per file, and across files of a multi-file model same-named blocks
pool their actors at validation (separation of duty and delegation checks
span the union). A block's capabilities resolve against the union namespace,
so a block may bind to a class declared in another package, and every `when`
condition is type-checked against its capability's class.

```mox
package nz.example.support

class Ticket {
    id readonly String ticketNo
    boolean internal
    int refundCents
}

actors Support {
    actor Agent
    actor Manager

    capability RaiseRefund on Ticket
    capability ResolveTicket on Ticket

    grant Agent {
        permit RaiseRefund when (refundCents > 0 && refundCents <= 5000)
    }

    grant Manager {
        permit ResolveTicket
    }

    never_both { RaiseRefund, ResolveTicket }
}
```

The same block in a standalone `Support.actor` file (with
`import "support.mox"`) produces an identical `ActorsDef` — the two surfaces
differ only in where the block lives and how the artifact is emitted (one
multi-package `Model` vs a standalone `ActorModel`).

A model may span multiple `.mox` files — one package per file, named by its
`package` declaration. Compiling several files produces **one** Core IR
artifact whose `packages` follow the input order (for the CLI, the sorted path
order of the expanded inputs). Declarations may reference types from
any package of the compilation:

- A bare single-segment name must be unique across **all** packages; if
  several declare it, the reference is an error (`ambiguous type \`X\`;
  qualify as \`p.X\``) whose help lists the matching packages.
- A qualified `<package>.<Name>` must match exactly one package.

Cross-package `refers`, `extends`, and attribute types (enums, datatypes,
vocabularies) are allowed; constraint family and enum-literal checks see
through the package boundary. `contains`/`container` targets and `opposite`
pairings must live in the declaring class's package: cross-package ownership
and cross-package opposites are errors.

### Importing JSON Schema types

A `.mox` package can import JSON Schema types into its namespace — the
`import_schema_decl` production of the grammar authority
(`import schema "<path>" (as <name>)?`):

```mox
package nz.example.todos

import schema "../tests/conformance/models/import_schema/todo_item.json" as TodoItem
import schema "../tests/conformance/models/import_schema/todo_list.json"

/// The aggregate root, referring to two imported schema types.
class TodoList {
    refers TodoItem[] items
    refers todo_list meta
}
```

The imported name is the `as` alias when present, otherwise the import
path's **file stem** (`"schemas/todo_list.json"` imports as `todo_list`).
A stem-derived name must be a valid identifier (`.mox` identifier rules) —
anything else needs an explicit alias. The path resolves **relative to the
declaring `.mox` file's directory**, like `.actor` imports.

**v1 semantics are opaque.** An import registers a *nominal, feature-less
class* in the importing package's namespace: `refers TodoItem` resolves to
`TypeRef::Class` in that package, and the lowered IR carries an empty
`ClassDef` named `TodoItem`. No features, enums, or datatypes are derived
from the JSON content; structural lowering is future work. The content is
still **validated** — it must parse as JSON, and a declared import must be
provided at all.

The `schema` word is a **contextual keyword** (like `format` inside
datatype blocks and `to` on delegation lines): it is an ordinary
identifier everywhere else, and existing models may keep using `schema` as
a class, feature, or parameter name. Escaped `^schema` is never the
keyword.

Collisions are errors naming both sources:

- an import name (alias or stem) that matches a declared class, interface,
  enum, datatype, vocabulary, or actors block of the same package;
- the same name imported twice (whether from the same or different paths);
- two alias-less imports whose file stems collide.

Malformed declarations are syntax errors: a missing path literal after
`import schema`, or a missing name after `as`.

**Resolution contract.** The driver stays filesystem-free: import content
arrives as text. `pherolang check`/`ir`/`gen` read each import file from disk
(relative to the model, as above) and hand it to the driver; a missing file
is a clean CLI error naming the path. Embedded callers (tests, language
servers) pass content through `phero_driver::SchemaImports`, keyed by the
*(mox file path, import path)* pair exactly as named; `compile_str` and
`compile_files` provide nothing, so a model with `import schema`
declarations compiled through them errors with
`imported schema '<path>' was not provided`.

`pherolang fmt` canonicalizes import-schema declarations into a section
directly after the `package` declaration, before every other declaration —
one per line, no blank lines between them (the `.actor` import rule).

### Importing Rune models

A `.mox` package can import a Rune DSL (`.rosetta`) file, whose namespaces
lower into synthetic Phero Lang packages — the `import_rune_decl` production
of the grammar authority (`import rune "<path>"`, no alias):

```mox
package nz.example.pricing

import rune "../examples/pricing/pricing.rosetta"

/// The lowered `pricing.model` package carries the Rune namespace's
/// functions (signature-only operations with verbatim `"rosetta"` bodies);
/// the `zonedDateTime` reference pulls in the `com.rosetta.model` builtin
/// package. See `examples/pricing/pricing.mox` — the canonical example this fence
/// mirrors.
class Quote {
    String symbol
    double notional
}
```

The path resolves **relative to the declaring `.mox` file's directory**,
like `import schema`. A whole namespace set is imported, not one type, so
the declaration takes no `as` alias (an `as` clause after `import rune`
is a syntax error). `import sigil` is the pre-0.5 spelling of the same
declaration: it parses to the identical import until 1.0, and `pherolang fmt`
rewrites it to `import rune`. Beyond the named file, `pherolang check`/`ir`/`gen` also
read every other `*.rosetta` file in the named file's directory (walking
subdirectories, skipping dot and `target` directories) as **candidate**
files, so rosetta-internal namespace imports (`import a.b.*`,
`import a.b.C`) resolve transitively; the driver lowers only the namespace
closure the named files actually need, and candidates that end up
unselected are never diagnosed — an unrelated broken file next to the
import must not block the model.

**Lowering.** Each rosetta namespace becomes one synthetic Phero Lang package
named after the namespace, appended after every declared `.mox` package of
the compilation (the same namespace across files merges into one package).
Elements map:

| Rune | Phero Lang |
|---|---|
| `type T: <"…">` | `class T` — attributes → attribute features, `extends` kept, the `definition` string → the class'/feature's description |
| `choice C: <"…">` | `interface C` (choice options do not survive: a Phero Lang interface declares no features); a `type` whose super type is a choice extends the interface |
| `enum E: <"…">` | `enum E` — literals in declaration order with **synthesized integer values `0..n-1`** (Phero Lang enums require ints; this is the lowering contract); `displayName "…"` → the literal's `as` label, `definition` → description |
| `typeAlias X: <"…"> t` | `type X wraps t` when `t` maps to a Phero Lang primitive, an opaque datatype otherwise |

Attribute cardinalities map verbatim (`(1..1)`, `(0..1)`, `(0..*)`,
`(2..10)`, …). Attribute `override`s lower as ordinary features. Conditions,
annotation references, labels, rule references, and doc references are
skipped in v1.

A `func` or `library function` declaration lowers to a **signature-only
operation** on the namespace package's `functions` (`phero_ir::Operation` —
the node domain `op`s use, minus a receiver): `inputs` → parameters with
their cardinalities (the required `(1..1)` stays unset, the domain-operation
convention), the `output` → the return type **and the output's cardinality
→ the operation's return multiplicity** (`returnMultiplicity` on the wire;
`(0..1)` and `(0..*)` lower verbatim so call sites type the call as
`Option`/`List` and backends emit the lifted return shape — phero-expr and
the Rust backend do), the `definition` string → the
description, and a `library function`'s array parameters carry a `0..*`
multiplicity (a library function's return carries no cardinality in the
Rune AST, so its return multiplicity always stays unset). A func without
an `output` cannot become an operation (Phero Lang
operations always return) and is skipped with a warning naming it. The
declaration's complete Rune source is embedded **ends-trimmed verbatim**
(the declaration's text without trailing whitespace — Rune element spans
consume trailing blank lines; interior indentation is never reformatted) as the
operation's `"rosetta"` body target. A statement-bearing function (a
dispatch head, or any non-empty conditions, aliases, or `set`/`add`
statements) additionally carries its lowered, type-checked statement body
beside it as the **`"rune"`** target — one canonical JSON string whose
expression slots are phero-expr programs; a fragment phero-expr cannot type
defers with a warning and the verbatim text stands alone (the generation-time
deferral contract). Making the statements executable is the Rune body
translation design, [`docs/RUNE-BODIES.md`](RUNE-BODIES.md) — landed: the
Rust backend emits a checked `"rune"` body as straight-line Rust and keeps
the `todo!()` stub only for functions without one (statement-less,
driver-deferred, or library functions); a present-but-invalid `"rune"`
payload is a generate-time error naming the function. Functions are
not types: they never join the `.mox`-side resolution namespace (an
attribute typed by a function stays an error), and builtin
`com.rosetta.model` functions stay implicit.

The builtin `com.rosetta.model` namespace — which Rune implicitly
wildcard-imports into every model — maps to Phero Lang primitives where
counterparts exist (`boolean` → `boolean`, `string` → `String`, `int` →
`int`, `number` → `double`, `date` → `date`); everything else it declares
without one (`time`, `pattern`, the `dateTime`/`zonedDateTime` family,
`calculation`, the `SerializationFormat` enum) lowers to an opaque
datatype/enum in the synthetic `com.rosetta.model` package so references
resolve. That package is emitted **only when something from it is actually
referenced** by lowered content. Only the imported *user* namespaces join
the `.mox`-side resolution namespace: a `.mox` reference to `number` or
`time` stays an unknown-type error (the coinciding `string`/`int`/
`boolean`/`date` resolve as the Phero Lang primitives they always were).

Skipped elements in v1: `rule`, `report`, external rule sources,
`schema`/`body`/`corpus`/`segment`, `metaType`, and `annotation`
declarations.

Collisions are errors naming both sources: a synthetic package name
(the rosetta namespace) that matches a declared `.mox` package of the
compilation is rejected, whether from a user namespace or the referenced
`com.rosetta.model` builtin. Everything lowered is ordinary `Model`
content — downstream resolution, `.actor` capability targets, `.ddd`
designs, and backends see it unchanged.

Rune parse and resolution diagnostics render against the rosetta source,
tagged with its path (the way multi-file models render per file); any
error blocks the artifact. The CLI reads the rosetta files from disk (a
missing file is a clean CLI error naming the resolved path).

**Resolution contract.** The driver stays filesystem-free: rosetta content
arrives as text. Embedded callers (tests, language servers) pass content
through `phero_driver::RuneImports`, keyed by the *(mox file path, import
path)* pair exactly as named — additional entries for the same mox path
are the candidate files described above. Every compile entry point takes
one `phero_driver::DomainImports` bundle holding the `SchemaImports` and
`RuneImports` maps; the empty `DomainImports::default()` provides
nothing, so a model with `import rune` declarations compiled through it
errors with ``imported rune '<path>' was not provided``. (For the
`.actor`/`.ddd` entry points the bundle carries the `.actor`/`.ddd`
file's domains' import content, keyed by each domain's path.)

`pherolang fmt` canonicalizes both import kinds into a section directly
after the `package` declaration, before every other declaration.

**Rune files on their own.** A `.rosetta` file is also a surface in its own
right. `pherolang check`, `ir` and `build` compile it with the same candidate
pool an `import rune` reads: the other `*.rosetta` files under its directory,
resolving the namespaces it imports. `ir` emits the Rune model, the
versioned `phero_ir::rune::RuneModel` artifact that the Rune conformance
suite and the Java oracle pin; the Rune toolchain and the artifact are
specified in [RUNE.md](RUNE.md). Several `.rosetta` files given to `ir` together compile as
exactly those files. `pherolang fmt` formats `.rosetta` files too. The Rune formatter is
line-preserving: it keeps every line break and the token sequence, and
normalizes indentation (4 spaces), spacing within a line and blank lines.

```rosetta
namespace pricing.model

type Instrument: <"A tradable instrument.">
    symbol string (1..1) <"The ticker symbol.">

func priceQuote: <"Compute the price of a quote.">
    inputs:
        notional number (1..1)
    output:
        price number (1..1)

    set price:
        notional
```

### Classes and features

The declaration forms — `class_decl` and the six feature kinds with their
modifiers, multiplicities, defaults, op bodies, and constraint blocks — are
normative in the parser module docs under [*`.mox` model
sources*](https://docs.rs/phero-syntax/latest/phero_syntax/parser/index.html);
what follows is what they mean.

- **`contains`** — by-value ownership (Ecore containment). The child's
  container back-pointer is its `opposite`.
- **`refers`** — a cross reference: a link, serialized as `{"$ref": "id"}`.
- **`container`** — the owner slot; always `0..1`, never written with a
  multiplicity. Opposites are **mutual and validated**: `contains` pairs with
  `container`, `refers` with `refers`.
- **Modifiers**: `readonly` suppresses setters (and marks schema properties
  `readOnly`); `id` declares identity (carried; semantics land with Tier 1).
  Both warn when applied to `op`.
- **`op`** bodies are per-target: `{ rust { ... } csharp { ... } }` blocks
  whose text is embedded **verbatim** by the backend that owns the target
  (`rust` in Tier 1). `expr` is the Tier-2 pseudo-target: it holds the
  neutral expression language, which every backend lowers (see
  `docs/EXPRESSIONS.md`). A `rust` and an `expr` body on the same operation
  conflict. Body-less operations stay abstract hooks, implemented by hand in
  target code.
- **`derived`** features are computed, not stored; a body must be the neutral
  expression language in a single `expr { ... }` block (Tier 2), e.g.
  `derived String citation { expr { title } }`. Backends lower it into a
  getter; a bare `{ ... }` body is rejected. A derived feature may also carry
  a constraint block — alone or after the body — for the collection
  constraints (`unique`, `set`).
- **Defaults**: string/int/boolean literals or an enum literal name (for
  enum-typed attributes only).
- **Constraints** (attributes only) declare value bounds, e.g.
  `String sku { pattern "[A-Z]{3}-[0-9]{4}" minLength 3 maxLength 12 }` or
  `int stock { minimum 0 maximum 1000 }`. Each keyword may appear at most
  once, except `example` (below). A constraint family is admitted by the
  most explicit type knowledge available: the string family
  (`pattern`/`minLength`/`maxLength`) requires a `string` primitive; the numeric family (`minimum`/`maximum`) requires a
  numeric primitive — the integer primitives and the IEEE `float`/`double`
  alike (bounds are declared as integers and hold for the floating values
  they bound; IEEE semantics apply, so the expression language's
  checked-overflow rule R1 is not a concern here). A datatype-typed
  attribute defaults to the string
  family — its platform type is opaque — and rejects numeric bounds. A
  vocabulary-typed attribute follows its `key` facet's declared primitive
  type (`String` admits the string family, a numeric key the numeric
  family); constraints are rejected outright when the key facet cannot be
  resolved. An enum-typed attribute carries a dual value space: all five
  keywords apply — the string family bounds literal names, the numeric
  family bounds literal values — and both may coexist; a numeric or length
  bound that admits zero literals is a compile error, while `pattern` is
  allowed but never statically validated (descriptive only). Class and
  interface types take no value bounds. Length bounds must be non-negative
  and `min` ≤ `max` in both families. On a many-valued attribute the
  value bounds apply to the elements. The **collection constraints** — the
  value-less `unique` and `set` — are admitted on every many-valued feature
  kind (attributes, `contains`, `refers`, and `derived`) and rejected on a
  single-valued one; value bounds stay attribute-only, so a `pattern`,
  length, or numeric bound on a relationship or derived feature is an error
  naming the constraint family. A `derived` feature may carry a constraint
  block with or without a body (`derived String[] tags { set }`,
  `derived String[] tags { expr { ... } } { set }`). They surface as the
  JSON Schema keywords of the same names (`pattern`, `minLength`,
  `maxLength`, `minimum`, `maximum`, `uniqueItems`).
- **Examples** (attributes only) list sample values the attribute accepts:
  `String code { pattern "[A-Z]{2}" example "NZ" example "AU" }`. `example`
  may repeat; the examples keep their declaration order. A string-family
  attribute takes quoted strings, a numeric one integers, and an enum-typed
  one the quoted name of one of its literals; `boolean` and `char`
  attributes take none. Each example must satisfy the attribute's length
  and numeric bounds. `pattern` is not checked here, because the language
  has no regex engine of its own; a backend that enforces the pattern
  checks the examples with the engine it runs. Examples surface as JSON
  Schema `examples` (inside `items` for a many-valued attribute) and are
  for consumers that need a valid value, such as generated contract tests
  and API documentation.

Multiplicity shorthand: `[]` = `[0..*]`; absent: attributes are `1..1`,
`contains`/`refers` are `0..*`, `container` and `derived` are `0..1`.

### Collections: lists and sets

Multiplicity answers *how many*; the constraint block answers *what kind*.
Two collection kinds exist, and a feature without a collection constraint is
a list:

| Kind | Order | Duplicates | Spelling | Core IR |
|---|---|---|---|---|
| list | insertion/declaration order preserved | allowed | `String[] tags` | `collection` absent |
| list + `unique` | insertion/declaration order preserved | rejected | `String[] tags { unique }` | `collection` absent, `constraints.unique: true` |
| set | unordered | rejected | `String[] tags { set }` | `collection: "set"` **and** `constraints.unique: true` |

- **`set` implies `unique`.** A set is unordered *and* duplicate-free, so it
  lowers both markers; writing `{ unique set }` is legal but redundant, and
  `pherolang fmt` canonicalises it to `{ set }`. A unique list is ordered —
  the two are not interchangeable. `pherolang artifact check` rejects an
  artifact whose `collection: "set"` lacks `constraints.unique`, carries a
  collection kind on a single-valued feature, or puts one on a `container`
  (the single-valued owner slot).
- **Where the block is legal.** `unique`/`set` apply to many-valued
  attributes, `contains`, `refers`, and `derived` features. A single-valued
  feature rejects either with a spanned error; value bounds
  (`pattern`, `minLength`, `maxLength`, `minimum`, `maximum`) remain
  attribute-only. Container features take no constraint block.
- **Ordering.** A list's order is insertion/declaration order and is a real
  domain fact (a playlist, a sequence of steps). A user-controlled order is
  modelled as an explicit ordinal feature (`int position`) plus a list —
  never as persistence metadata. A set has no semantic order.
- **Deterministic serialization.** A set serializes as a JSON array in sorted
  order by the element's comparison key (strings lexicographic, numbers
  numeric, enums by declared variant, datatypes by wrapped value, references
  by canonical id), so byte-golden output is reproducible. Consumers must not
  read meaning into that order; equality is order-insensitive by
  construction.
- **JSON Schema.** Both a set and a unique list emit `uniqueItems: true` on
  the array schema. JSON Schema has no standard "unordered" keyword and none
  is invented, so the list/set distinction lives in the artifact
  (`collection`) alone; the schema governs duplicate-freedom, the artifact
  the semantic kind.
- **Backend boundary (Rust).** The Rust backend stores a set as
  `std::collections::BTreeSet<T>` (deterministic iteration, order-insensitive
  equality) and a list as `Vec<T>`. A set element must be totally ordered —
  every primitive except the IEEE `float`/`double` (dates are ordered),
  enums, datatypes, vocabularies, and class references (their generated
  slotmap key type is `Ord`) qualify; a `float`/`double` set is rejected at
  generation time with an error naming the feature and type. The documented
  fallback is an ordered unique list (`double[] scores { unique }`). `.ddd`
  operation signatures carry multiplicity but **no collection kind**: the
  kind belongs to the feature, and a signature is the callee's contract (see
  [`docs/DDD.md`](DDD.md#sculptor-concept-mapping)).

**Deliberate non-goals (v1).** These are documented holes, not accidents:

| Not carried | Why | Workaround |
|---|---|---|
| `Map<K, V>` | JSON Schema has no map type (dynamic keys are not type-checkable the same way), key ordering is unspecified, and no in-tree backend needs one. `TypeRef::Map { key, value }` remains additive if a real need lands | a pair class (`class CurrencyRate { String currency; double rate; }`) plus `contains CurrencyRate[]` when the map is a domain concept; an opaque datatype wrapping a platform map when it is an implementation detail; a `refers` to an entity keyed by the map's key when the values are entities |
| `Bag<T>` | a multiset is a storage/persistence need, not a domain fact; duplicates are the exception | a list, plus `unique` when duplicates are illegal |
| `orderby` / `orderColumn` | JPA persistence metadata (`@OrderBy`/`@OrderColumn`), a storage knob rather than a domain fact | an explicit `int position` feature plus a list; the owning backend derives its storage ordering |
| `Collection<T>` / `Set<T>` / `List<T>` as generic types | cardinality is orthogonal to the element type, and generic collection types leak platform APIs into the domain | multiplicity plus the collection constraint: `T[]`, `T[] { unique }`, `T[] { set }` |
| Sorted-set ordering semantics | a set has no order beyond deterministic serialization | sort in the consumer for a presentation order |

A class may declare its storage table right after the name:
`class PayRunStatus table "pay_run_status" { ... }` (the `table_annotation`
production of `class_decl`, normative in the parser module docs). The
driver carries the override verbatim as the IR's
`ClassDef.tableName`; without it, consumers derive the table from the
class's stripped module name, exactly as they derive the module path
itself. `table` is an ordinary identifier everywhere else — a class,
feature, or enum may still be named `table` — and the annotation is class
grammar only (enums have no table).

Downstream, consumers derive one module path per declaration: the name
with one trailing `Type` suffix removed, then snake_case. `PayRun` and
`PayRunType` both strip to `pay_run`; `TypeWriter` keeps its name (the
suffix strips only at the end, once); `PayRunTypeType` strips to
`pay_run_type`. Two declarations in one package that strip to the same
identifier — classes or enums, in any combination — would generate the
same module path and one overwrites the other, so the compiler rejects
the pair (E0300, spanning the later declaration and naming both).
Classes that map to the same *effective* table name (a declared `table`
override, else the derived default) are rejected the same way (E0301) —
without an override this is implied by a stripped-name collision, so
E0301 fires only when an override forces two distinct module names onto
one table. A pair where either class is a **containment target** (some
class declares a `contains` feature targeting it) is exempt: a contained
value object shares its owner's module downstream by design, so the
entity + value-object pairing (`PayRun` containing `PayRunType`)
compiles. Rename one of the declarations to resolve an E0300; give one
class a distinct `table "…"` to resolve an E0301.

### Register classes

A `register` declaration declares a **register class** — an org/role noun
space the generated app can list, join, and reference (issue pherolang#181):

```mox
package nz.example.org

/// A role in the organisation.
register Role {
    /// The role's display name.
    String display_name
    String[0..1] badge = "none"
    String code { pattern "[A-Z]{2,8}" minLength 2 }
}

/// A person holding zero or more organisational roles.
class Person {
    id String email
    refers Role[] roles
}
```

The `register_decl` production is normative in the parser module docs under
[*`.mox` model sources*](https://docs.rs/phero-syntax/latest/phero_syntax/parser/index.html).
A register body holds the `attribute` production only — attributes with
their modifiers, multiplicities, defaults, and constraint blocks, exactly
like a class body. Relationship features are **not part of the v1 register
grammar**: `contains`, `refers`, `container`, `op`, and `derived` in a
register body are parse errors, as are `extends` and the `table "…"`
annotation. (Other classes may still `refers`/`contains` a register class;
the flat noun space means a register class itself declares no relations.)

A register declaration lowers onto the standard Core IR as a **plain
`ClassDef`** — its attributes as attribute features with the same stable-ID
contract — plus the additive `kind` marker (`phero-ir` wire-contract rule 16):
`"kind": "register"` on the serialized class. The marker is the *only*
difference: ordinary classes carry no `kind` field at all, so models without
register declarations compile to byte-identical artifacts, and every
backend treats register classes as ordinary classes.

Register classes join every existing class-level rule unchanged: the
package namespace (a register class is a class for `refers`/`extends`
targets and for the union namespace), the duplicate-declaration check, the
stripped-name and effective-table uniqueness rules (E0300/E0301), and
feature-id assignment.

`register` is a **contextual word**, not a keyword: it is special only at
the top-level item position (no other `.mox` item starts with a bare
identifier). A class, feature, enum, or datatype may still be named
`register`, and the word stays a plain name inside every body. Escaped
`^register` is always an ordinary identifier.

### Primitives and the `date` type

Attribute, parameter, and facet positions admit the built-in primitives
`String int long short float double boolean byte char` and, since issue #9,
the calendar **`date`**: a timezone-less, time-less civil day that
serializes as an ISO-8601 `YYYY-MM-DD` string. In expressions a date value
is written `date("2026-09-17")` and carries typed ordering plus the
calendar algebra (`plus_days`, `plus_months`, `diff_days`) — the normative
rules are R5–R8 in `docs/EXPRESSIONS.md`. A declared type shadows the
like-named built-in, so a pre-existing `type Date wraps opaque { ... }`
datatype keeps working; write lowercase `date` for the primitive. Dates
take **no declared defaults** (a `= "…"` default on a `date` attribute is a
compile error; generated required date fields anchor at the epoch
1970-01-01) and admit no constraint keywords. `datetime` does not exist in
this milestone, and the expression language has no clock: "as at date D"
queries take dates as parameters or attributes. The date facet type
(`facet date …`) is likewise not supported yet.

### Enums, datatypes, interfaces, vocabularies

The declaration forms — `enum_decl` (with literals), `type_decl` (with the
datatype block's bindings, `format` entry, and `create`/`convert` bodies),
`interface_decl`, and `vocabulary_decl` — are normative in the parser module
docs under [*`.mox` model
sources*](https://docs.rs/phero-syntax/latest/phero_syntax/parser/index.html).

- **Enums** carry integer values (required) and optional labels: `Mystery as
  "M" = 0`. Backends emit real enums; canonical JSON uses the literal name.
- **Datatypes** wrap platform types opaquely: `type Date wraps opaque { rust
  "chrono::NaiveDate" ... }`. Bindings are per-target hints, never generated
  dependencies. The block may also declare at most one `create` and one
  `convert` entry — target-tagged raw bodies of the same shape as `op`
  bodies, carried on the IR's `DatatypeDef` next to the bindings. A datatype
  may also declare one **`format`**
  hint: `type Email wraps String { format "email" }`. `format` is a reserved key
  inside the datatype block: the unescaped key declares the format (never a
  target binding), at most once, and a binding target literally named
  `format` (only writable escaped, `^format "…"`) is an error. The hint
  surfaces as the JSON Schema `format` keyword on that datatype's schema in
  both profiles; it is a wire-level contract only — no runtime validation is
  implied.
- **Vocabularies** reference well-known external code sets. The declaration
  names the source, version, key facet, and typed facets. Snapshots are
  vendored to `vocab/<source>@<version>.json` and pinned by sha256 in
  `model.lock` — only `pherolang vocab fetch` touches the network; compilation
  is hermetic. Entries are embedded in the IR, and every backend materializes
  the vocabulary as a closed set of keys with facet accessors.

## Actor policy files (.actor)

Actor policy surfaces can also live in standalone `.actor` files, compiled
separately from the domain and emitted as their own ActorModel artifact for
the Cedar backend. The file grammar (`actor_file`, `import_decl`) and the
shared `actors_block` production it consists of are normative in the parser
module docs under [*`.actor` policy
files*](https://docs.rs/phero-syntax/latest/phero_syntax/parser/index.html);
what follows is what it means.

The `actors` block grammar is identical to the inline `actors` block of a
`.mox` model. Import paths are resolved **relative to the `.actor` file's
directory** and may name any `.mox` domain; multiple imports are allowed and
duplicates are collapsed. An imported domain's own `import schema` and
`import rune` declarations are provided too (the CLI reads that content
from disk relative to the domain file), so capabilities may target lowered
JSON-Schema and Rune types like any other class. The compiled policy set is the **union** of the
actor file's blocks followed by every imported domain's inline blocks
(in that order), so capabilities typecheck against the imported domain's
classes (`permit EscalateTicket when (amount > 0)` resolves `amount` on
`Ticket`), and the separation-of-duty checks span files. `when` conditions
are restricted to a decidable subset at Cedar generation time — literals,
primitive attributes (`float`/`double` as Cedar `decimal`s), and the operators
— and anything without a Cedar mapping (`let`, `if`, lambdas, collection
algebra, `?.`, `?:`, `null`, list literals, calls, `/`, decimal arithmetic,
and dates, since Cedar has no date type) is a generate-time error naming the
capability ([CEDAR.md](CEDAR.md#conditions)).

`agent` declares an autonomous LLM agent; the plain `actor` remains the
human principal. Both take the same optional `extends` clause, and a
declared kind is inherited: an actor that declares no kind takes the
nearest ancestor's declared kind, defaulting to human. `extends` confers
authority: an agent's effective permits are its own grants plus its
ancestors' (the same rule `gen tools` and the delegation containment
check use), so generated Cedar output addresses every holder — the
action's `principalTypes` list the actors whose effective permits (or
forbid bindings) reach it, and each grant entry emits one policy per
holding actor, because Cedar's `is` matches the exact principal type and
hierarchy membership (`memberOfTypes`) alone would leave an agent's
request validated but unauthorized.

### Session kinds

A grant or delegation effect entry may carry a session-kind modifier between
the effect and the capability name — `permit human SubmitPayRun when
(payRunStatus == PayRunStatus.Draft)` (human sessions only),
`forbid agent IngestHours` (automation sessions only), `permit SubmitPayRun`
(unchanged: any session). In context:

```mox
package payroll

enum PayRunStatus { Draft = 0 Approved = 1 }

class PayRun {
    id String id
    PayRunStatus payRunStatus
}

actors Payroll {
    actor Finance
    agent Helper extends Finance
    capability SubmitPayRun on PayRun
    capability IngestHours on PayRun

    grant Finance {
        permit human SubmitPayRun when (payRunStatus == PayRunStatus.Draft)
        forbid agent IngestHours
    }
}
```

The semantics are a closed three-valued set on the entry:

| Modifier | Meaning | IR (`GrantEntry.sessionKind`) |
|---|---|---|
| `human` | human sessions only | `"human"` |
| `agent` | automation (LLM-agent) sessions only | `"agent"` |
| *(absent)* | any session kind — the default | `any` (omitted on the wire) |

The Cedar backend enforces the modifier through the request context
(pherolang#469): a `human`/`agent` grant entry lowers to a policy gated on
`context.sessionKind == "human"` (or `"agent"`) and joined with the entry's
own condition, and the schema declares a **required** `sessionKind: String`
on exactly the actions carrying such an entry. The host supplies the kind of
session the request was authenticated as; a missing value fails request
validation instead of widening the grant. All-`any` actions keep an empty
context and byte-identical output; delegation evidence comments name each
restricted entry (` sessions: <Capability>=<kind>`). See [CEDAR.md](CEDAR.md).

`agent` is the real lexer keyword — a capability named `agent` needs the
`^agent` escape, so an unescaped `agent` in the modifier position is always
the modifier. `human` is *contextual*: it is the modifier iff the next token
is a valid capability-name token, so

- `permit human X` restricts the permit of `X` to human sessions;
- `permit human when (...)` permits a capability literally named `human`
  with a guard (`when` is a keyword, not a name);
- `permit human obligation done` attaches an obligation to the capability
  `human`;
- `permit robot X` is a parse error — no other kind words are accepted.

Delegation entries reuse the grant-entry grammar, so a delegated entry may
carry the same modifier. The formatter renders the modifier on the entry's
line (`permit human X`).

### Capability scopes

A capability may carry a scope body naming what it authorizes
([pherolang#371](https://github.com/yestechgroup/pherolang/issues/371)):

```actor
import "../tests/conformance/ddd/lifecycle.mox"

actors Shop {
    actor Clerk
    capability SeeDeletedOrders on Order { scope CollectionVisibility }
    capability RestoreOrder on Order { scope Restore }
    capability PurgeOrder on Order { scope Purge }

    grant Clerk {
        permit SeeDeletedOrders
        permit RestoreOrder when (orderNo != "")
    }
}
```

| Scope | Meaning | IR (`CapabilityDef.scope`) |
|---|---|---|
| `CollectionVisibility` | widens collection reads (list, get, include) to soft-deleted records — a **collection-scope** decision made before records load, lowered by a backend as a session fact AND-composed with tenancy | `"collectionVisibility"` |
| `Restore` | restores a soft-deleted record (per record) | `"restore"` |
| `Purge` | removes a soft-deleted record for good — a hard delete, distinct from the soft-deleting CRUD `delete` (per record) | `"purge"` |
| *(absent)* | an ordinary per-record capability | omitted on the wire |

`scope` is contextual (only inside the capability's braces); the value is
validated by the driver: an unknown word is `E0750` with a did-you-mean. A
`CollectionVisibility` capability has no record to guard, so a grant or
delegation entry of it carrying `when` is `E0752`. When the compile is
given designs, every scoped capability's class must declare a soft-deleting
[`lifecycle`](DDD.md#persistence-lifecycle) (`E0751`). The formatter keeps
the body on the capability's line (`capability X on T { scope Restore }`).
The field is additive (`ACTOR_MODEL_FORMAT_VERSION` stays 2) and the Cedar
output is unchanged: the scope is metadata for the consumer that enforces
the lifecycle, which must refuse an artifact whose scoped capabilities it
cannot honour.

Blocks declare obligations with `obligation <name>` lines — the named
follow-through actions entries attach — under the same discipline as
purposes: several per block, duplicates within a block are errors, and the
declared set pools union-wide across blocks. Grant and delegation entries
may only name declared obligations; an undeclared name is a compile error
naming the grant (by actor) or delegation and the obligation.

A `delegation` is a named transfer of authority from one actor to another:
`from` and `to` are required, in that order, and the body holds only effect
entries (`cedar { ... }` is rejected inside a delegation; an empty body is
legal). Blocks declare purposes with `purpose <name>` lines: several per
block are allowed, duplicates within a block are errors, and the same name
in different blocks is legal. A delegation may carry one optional `purpose`
line — after `to`, before the entries — naming a purpose declared in the
union of the file's blocks and every imported domain's inline blocks; an
undeclared name is a compile error naming the delegation and the purpose.
The driver enforces a containment invariant: every capability a
delegation permits must already be an effective permit of the target agent
— through its own grants, inherited ones included — so a delegation cannot
confer authority the target does not already hold, and `to` must name an
agent (a [data-backed delegation](#data-backed-delegations) is the
exception: it carries the delegator's authority instead). `never_both`
exclusivity is checked over grant and delegation permits combined; in Cedar
output each group also lowers to forbids keyed on the host-supplied
`context.performed` history. Static delegations surface only as evidence
comments (`// delegation Name: from -> to (N capabilities)`, then
` purpose: <P>`): the driver checks them, and runtime enforcement — of
permits and purpose alike — belongs to the authorization gateway. `pherolang gen tools`
projects this authorization model into each agent's tool manifest — the
agent's effective grant permits plus the delegation bindings scoped to it;
human actors are omitted.

### Data-backed delegations

A static delegation says which actor *type* may carry another's authority;
it cannot say *whose rows*. A **data-backed delegation**
([pherolang#501](https://github.com/yestechgroup/pherolang/issues/501))
binds the delegated permits to a modeled grant record, so they hold only
while a record the resource's owner controls says so:

```mox
package leave

class Organization {
    id String organizationId
}

class AdvisorFirm {
    id String advisorFirmId
}

enum AdvisorAccessStatus {
    Active = 0
    Revoked = 1
}

enum AdvisoryScope {
    ReadLeaveBalance = 0
}

/// The grant record: a client organization admits an advisor firm.
class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
    AdvisoryScope[] scope { set }
    AdvisorAccessStatus accessStatus
    date expiresOn
}

class LeaveBalance {
    id String leaveBalanceId
    refers Organization[1] organization
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor member of AdvisorFirm
    purpose AdvisoryServices
    capability ReadLeaveBalance on LeaveBalance

    grant Owner {
        permit ReadLeaveBalance
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        purpose AdvisoryServices
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
            while (accessStatus == AdvisorAccessStatus.Active && expiresOn >= today)
            scope scope
        permit ReadLeaveBalance
    }
}
```

(The conformance model
[`tests/conformance/models/delegation.mox`](../tests/conformance/models/delegation.mox)
adds an obligation, a `when` guard, and a second resource.)

The delegated permits hold for a principal `p` on a resource `r` exactly
when some `AdvisorAccess` record `g` has `g.advisorFirm` equal to the
instance `p` acts for, `g.clientOrganization` equal to `r`'s tenant, the
`while` condition holds over `g`, and `g.scope` contains the capability's
name. The pieces:

| Construct | Meaning | Checked |
|---|---|---|
| `tenant <Class>` | the class whose instances own the block's resources; at most one per block (`E0753`) | a class (`E0754`); every delegated capability's class needs exactly one single-valued reference to it — the resource's tenant (`E0761`) |
| `actor X member of <Class>` | the instance a session of `X` acts for (inherited along `extends`) | a class (`E0754`); the `to` actor of a data-backed delegation must have one, looked up across every actors block of the application (`E0755`) |
| `via <Class>` | the grant-record class | a class (`E0754`); the block must declare a `tenant` (`E0756`) |
| `grantee <feature>` | the grant's reference to the delegate's `member of` class | a single-valued `refers` (or `container`) feature to that class (`E0757`) |
| `grantor <feature>` | the grant's reference to the tenant | a single-valued reference to the `tenant` class (`E0757`) |
| `while (<condition>)` | when the grant is in force, optional | typed as a boolean over the grant record's features plus `today: date`, the host-supplied current date; a grant-record feature named `today` is `E0762` |
| `scope <feature>` | the grant's admitted capability names, optional | a stored many-valued `String` or enum attribute (`E0758`); an enum must have a literal per delegated capability (`E0759`) |

`member`, `of`, `tenant`, `via`, `grantee`, `grantor`, and `while` are
contextual words. `via` follows `from`/`to`/`purpose` and precedes every
entry; its sub-clauses are fixed in the order above, and the formatter puts
each on its own line one level deeper than `via`.

A data-backed delegation **confers** the delegator's authority rather than
narrowing the delegate's own: its `to` may be any actor (human or agent,
holding nothing), and every permit must instead be an effective permit of
the `from` actor. It carries only `permit` entries (`forbid` is `E0760`);
capabilities it does not list stay denied by default, so advisors that are
only delegated reads never write. Entries keep their own `when` guards,
session kinds, and obligations.

Both enforcement points derive from the artifact. The Cedar backend emits a
real permit per delegated entry, gated on the grant record the host passes
in the request context ([CEDAR.md](CEDAR.md#data-backed-delegations)). A
SQL row filter is the same join:
`EXISTS (SELECT 1 FROM advisor_access g WHERE g.advisor_firm = :member AND
g.client_organization = r.organization AND g.access_status = 'Active' AND
g.expires_on >= current_date AND 'ReadLeaveBalance' = ANY(g.scope))`. The
IR records the resolved tenant reference of each delegated capability
(`DelegationVia.tenants`) so no consumer re-derives it. In the semantic
graph, the delegate `actsFor` its member class and is `grantedVia` the grant
record, and each `delegates` edge names its `via` class. In a `pherolang gen
tools` manifest, an agent's data-backed delegation carries a `via` object —
`record` (`package::Name`), `grantee`, `grantor`, the verbatim `while`, and
`scope` — so the agent sees the grant its tools are bound by.

`pherolang fmt` formats `.actor` files with the same canonical layout rules
(imports first, one per line; then blocks).

## Canonical instance JSON

The cross-language exchange format (`$type`/`$id`/`$ref`):

```json
{
  "$type": "phero.instance",
  "formatVersion": 2,
  "model": "nz.example.library",
  "objects": [
    { "$type": "Library", "$id": "library/0", "name": "Default Name",
      "books": [
        { "$type": "Book", "$id": "book/0", "title": "Dune",
          "authors": [ { "$ref": "writer/0" } ] }
      ]
    },
    { "$type": "Writer", "$id": "writer/0", "name": "Frank",
      "books": [ { "$ref": "book/0" } ] }
  ]
}
```

Rules: ids are `<singular>/<n>` in per-class insertion order; containment is
inlined; **container features are never serialized** (reconstructed from
nesting on load); cross references are `$ref` links; enums serialize the
literal name, datatypes their inner string, `date` attributes their
ISO-8601 `YYYY-MM-DD` string (loading strict-parses it); optional attributes
are omitted when unset; loading is strict (unknown features, serialized
containers, duplicate ids, unresolved refs are errors). `load(save(x)) == x`
is a tested property, not an aspiration.

## Tools

| Command | Purpose |
|---|---|
| `pherolang check <file>...` | validate; ariadne-rendered diagnostics grouped per file (every surface: `.mox`, `.actor`, `.ddd`, `.evt`, `.deploy`, `.uc`, `.cmmn`, `.ifml`; a directory argument enters **project mode**: every supported surface under it is gathered into one snapshot and checked independently, each file's imports resolving map-first from the snapshot and sibling artifacts reused compile-once; an explicit list of several files dispatches each by its extension the same way, its `.mox` files compiling as one multi-package model) |
| `pherolang ir <file>... -o <out>` | emit the Core IR artifact (`.actor`: the ActorModel artifact; `.ddd`: the DDD design artifact; `.evt`: the EventModel artifact; `.uc`/`.cmmn`: the standalone artifact; several `.mox`: one multi-package model) |
| `pherolang build <paths>... -o <dir>` | one JSON artifact per supported input file at `<dir>/<input path>.json` — the `pherolang ir` artifact for that surface; the output directory defaults to `target/phero`; directories enter project mode like `check`; exits `1` when any file fails, while compiling files still emit |
| `pherolang gen rust <file>... -o <dir>` | arena-based Rust models |
| `pherolang gen json-schema <file>... --profile wire\|api -o <dir>` | JSON Schema |
| `pherolang gen cedar <file>... -o <dir>` | Cedar policies + schema (`.mox`: inline blocks; `.actor`: file + imported domains) |
| `pherolang gen tools <file>...` | per-agent tool manifest JSON on stdout (`.mox`: inline blocks; `.actor`: file + imported domains) |
| `pherolang vocab fetch <file>` | vendor + pin vocabulary snapshots |
| `pherolang fmt [--check] <files>\|-` | canonical formatting (comments kept) |
| `pherolang lsp` | language server (stdio) |

## Surfaces beyond this reference

Every surface follows the same pipeline — `check`, `ir`, and `fmt` dispatch
on its extension; each compiles to its own versioned artifact consumed by
downstream tools. This page is the `.mox`/`.actor` reference; the others:

- **`.ddd`** — a Sculptor-style DDD design layer (applications, modules,
  services, repositories, searches, and entity state machines) compiled
  against the domain models it imports. See [docs/DDD.md](DDD.md).
- **`.evt`** — event contracts: versioned events, the channels that
  publish them, and the subscriptions that deliver them, typed against the
  imported domains. See [docs/EVENTS.md](EVENTS.md).
- **`.deploy`** — deployment projections: one logical application bound to
  its designs and flows, projected onto capability-described targets
  through profiles and policies. See [docs/DEPLOY.md](DEPLOY.md).
- **`.uc`** — SysML v2 use case patterns: subjects, actors, anchored
  messages, performed steps, and successions, composed across all four
  import buckets. See [docs/USECASES.md](USECASES.md).
- **`.cmmn`** — CMMN 1.1 case management: cases, typed case files, plans,
  and sentry criteria, lowered by `phero-backend-cmmn` to the cmmn-rs
  engine's `CaseDefinition` JSON. See [docs/CMMN.md](CMMN.md).
- **`.ifml`** — interaction flows over the reference pattern library,
  type-checked against the imported domains. See [docs/IFML.md](IFML.md).

The examples directory (`examples/`, see its README) carries a canonical
example for every surface — the support-desk stack exercises seven of them
over one domain.
