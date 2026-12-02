# Rune DSL (.rosetta)

> **Learning the language?** Rune is the FINOS modelling language of the
> Common Domain Model; its user documentation lives upstream at
> [rune.finos.org](https://rune.finos.org). This page is the engineering
> contract for Phero Lang's in-tree Rune toolchain.

## Overview

`.rosetta` files are written in the **Rune DSL**, the language of the FINOS
[rune-dsl](https://github.com/finos/rune-dsl) project (formerly Rosetta) and
of the FINOS Common Domain Model. Phero Lang parses, resolves, formats,
checks and serves them in tree, with no Java at build or run time
([ADR 0012](adr/0012-rune-is-an-in-tree-surface.md)):

| Stage | Owner |
| --- | --- |
| lexer, parser, formatter | `phero_syntax::rune` (its own `RuneToken` lexer, [ADR 0013](adr/0013-rune-keeps-its-own-token-enum.md)); the normative EBNF lives in that module's docs |
| semantic model | `phero-rune-model`: a parser-independent model mirroring Rune's Ecore metamodel, expressions included |
| lowering, scoping, resolution | `phero-rune-resolve`: AST → model lowering, Xtext-faithful scoping, `resolve()`, and `wire::to_wire` |
| compile unit | `phero_driver::rune::compile_rune` (the `pherolang check`/`ir`/`build`/`verify` path) |
| artifact | `phero_ir::rune::RuneModel`, a versioned wire root |
| editor | `pherolang lsp`, the one server every surface uses ([GRAPH.md](GRAPH.md#the-lsp-contract), [EDITORS.md](EDITORS.md)) |

The FINOS Java implementation is the **behavioural oracle**, not a
dependency: the same sources must produce the same resolved model on both
sides, after the documented normalization (see [The Java
oracle](#the-java-oracle)). The vendored reference grammar
`docs/rune/reference/Rosetta.xtext` describes the surface language; the
semantic model is the compatibility boundary.

A `.mox` domain imports a Rune model with `import rune "<path>"`, and the
imported namespaces lower into synthetic Phero Lang packages every other
surface sees as ordinary domain classes. That lowering is specified in
[LANGUAGE.md](LANGUAGE.md#importing-rune-models) and, normatively, in the
`crates/phero-driver/src/rune/` module docs. `import sigil` is the pre-0.5
spelling of the same declaration: it parses to the identical import until
1.0, and `pherolang fmt` rewrites it to `import rune`.

## Compiling Rune files

```sh
pherolang check model.rosetta                # parse + resolve with the file's pool
pherolang ir model.rosetta                   # the RuneModel artifact
pherolang ir --exact a.rosetta b.rosetta     # exactly these files, no pool
pherolang fmt model.rosetta                  # the line-preserving formatter
pherolang verify model.rosetta -o r.json     # a receipt with a runeModel artifact
```

- **The pool.** One `.rosetta` input compiles with the `.rosetta` files under
  its directory (`phero_driver::workspace_imports::rosetta_candidates`: a
  depth-capped, sorted walk that skips dot and `target` directories),
  resolving the namespace closure the file imports. Files outside that
  closure are never diagnosed. Several explicit inputs compile exactly as
  given.
- **Failure.** A file fails on an error-severity diagnostic of its own, or
  when a resolved file does not parse. A resolution error still emits the
  model from `ir` (the diagnostics are part of the artifact), and the
  command exits `1`.
- **The formatter is line-preserving.** It keeps the author's line breaks
  and token sequence and normalizes indentation, in-line spacing and blank
  lines; it is a no-op on 135 of the 145 CDM files.
- **Receipts.** `verify` records the artifact as kind `runeModel` with its
  `formatVersion`, and the whole pool is part of the source closure
  ([RECEIPTS.md](RECEIPTS.md)).

## The artifact

`pherolang ir` emits a `phero_ir::rune::RuneModel` (`RUNE_MODEL_FORMAT_VERSION`
`1`). It follows the phero-ir wire rules like every other root: camelCase
keys, adjacently tagged `{"type", "value"}` enums, sparse collections (an
empty list or absent option is omitted), and a `formatVersion` gate. The
field-by-field contract is the `phero_ir::rune` module docs; the points a
consumer must know:

- `builtins` names the built-in library files the compile resolved against
  (`basictypes.rosetta`, `annotations.rosetta` in `com.rosetta.model`) by
  name, namespace and version. **Builtins are referenced, not carried**:
  their elements never appear in `files`.
- `files` holds one entry per user file: namespace, imports, root
  configurations, and its elements in declaration order. Element tags are
  `data`, `choice`, `enumeration`, `annotation`, `typeAlias`, `basicType`,
  `recordType`, `libraryFunction`, `function`, `rule`, `report`,
  `externalRuleSource`, `schema`, `body`, `corpus`, `segment` and
  `metaType`.
- Every reference carries the name **as written** plus, when it resolved,
  the fully qualified `resolved` name. Number literals stay source text.
- `diagnostics` carries the resolution diagnostics with their `phero-diagnostics`
  code, severity, file, model path and source range.
- `pherolang artifact check` recognizes the root by its `builtins`/`files`
  arrays.

The semantic graph reads the same artifact: each user file contributes
`rune*` nodes, joins one application with the `.mox` files that import it,
and every class, enum or datatype a `.mox` import lowers gets a `lowersFrom`
edge to its Rune element ([GRAPH.md](GRAPH.md)).

## Concept matrix

| Rune concept | Syntax | Ecore class | Phero Lang model | Resolved |
| --- | --- | --- | --- | --- |
| namespace | `namespace a.b` (+ `override`, `scope`, `version`) | `RosettaModel` | `ModelFile.namespace/scope/version` | n/a |
| import | `import a.b.* as x` | `Import` | `ModelFile.imports` | yes |
| qualifiable root | `isEvent root Foo;` | `RosettaQualifiableConfiguration` | `ModelFile.configurations` | yes |
| data type | `type Foo extends Bar:` | `simple.Data` | `SemanticElement::Data` | yes |
| choice | `choice Foo:` | `simple.Choice` | `SemanticElement::Data { is_choice }` | yes |
| attribute | `attr int (1..1) <"doc">` | `simple.Attribute` + `RosettaCardinality` | `Attribute` + `Cardinality` | yes |
| attribute override | `override attr int (1..1)` | `Attribute.override` | `Attribute.is_override` | yes |
| enum | `enum Foo extends Bar:` | `RosettaEnumeration` | `SemanticElement::Enumeration` | yes |
| enum value | `EUR displayName "Euro" <"doc">` | `RosettaEnumValue` | `EnumValue` | n/a |
| annotation declaration | `annotation metadata: [prefix M] attrs` | `simple.Annotation` | `SemanticElement::Annotation` | yes |
| annotation use | `[metadata scheme]`, qualifiers | `AnnotationRef` + `AnnotationQualifier` | `AnnotationRef` | yes |
| type alias | `typeAlias int(digits int): number(...)` + conditions | `RosettaTypeAlias` | `SemanticElement::TypeAlias` | yes, conditions included |
| basic type | `basicType number(digits int, ...)` | `RosettaBasicType` | `SemanticElement::BasicType` | yes |
| record type | `recordType date { day int }` | `RosettaRecordType` | `SemanticElement::RecordType` | yes |
| library function | `library function Min(x number) number` | `RosettaExternalFunction` | `SemanticElement::LibraryFunction` | yes |
| doc reference | `[docReference for path? Body Corpus (Seg "ref")* …]` | `RosettaDocReference` | `DocReference` | partly* |
| label | `[label "text"]`, `[label for path "t"]` | `LabelAnnotation` | `LabelAnnotation` | n/a |
| rule reference | `[ruleReference Rules]` / `[ruleReference empty]` | `RuleReferenceAnnotation` | `RuleReference` | target kind |
| condition | `condition Foo: <expr>` | `simple.Condition` | `Condition` + `expr::Expr` | annotations + symbol heads |
| function | `func Foo:` (inputs, output, aliases, operations) | `simple.Function` | `SemanticElement::Function` | yes, function-scoped |
| function dispatch | `func Foo(attr: Enum->VALUE)` | `simple.FunctionDispatch` | `Function.dispatch` | dispatch refs* |
| function extends | `func Foo extends Bar:` | `simple.Function.superFunction` | `Function.super_function` | target kind* |
| transform annotation | `[ingest X]` / `[enrich]` / `[projection Y]` | `simple.TransformAnnotation` | `Function.transform` | `SchemaOrFormat` scope* |
| alias | `alias name: expr` | `simple.ShortcutDeclaration` | `Function.shortcuts` | expression heads |
| operation | `set\|add root (-> seg)*: expr` | `simple.Operation` + `simple.Segment` | `Function.operations` | root + path chain |
| post-condition | `post-condition Foo: <expr>` | `simple.Condition` | `Function.post_conditions` | expression heads |
| rule | `reporting rule Foo from T:` | `RosettaRule` | `SemanticElement::Rule` | input + expression heads |
| report | `report Body Corpus in T+1 ...` | `RosettaReport` | `SemanticElement::Report` | regulatory refs, rules, types* |
| rule source | `rule source Foo extends Bar { }` | `RosettaExternalRuleSource` | `SemanticElement::ExternalRuleSource` | classes, attributes, rule refs |
| schema | `schema Foo JSON` | `Schema` | `SemanticElement::Schema` | annotations + format* |
| body / corpus / segment | `body T Foo`, `corpus ...`, `segment Foo` | `RosettaBody` / `RosettaCorpus` / `RosettaSegment` | the respective elements | n/a |
| meta type | `metaType Foo number` | `RosettaMetaType` | `SemanticElement::MetaType` | type |
| built-in types | `int`, `string`, `date`, `metadata`, ... | `RosettaBuiltinsService` | embedded `builtin/*.rosetta` | yes |
| expressions | literals, paths, operators, `filter`/`extract`/... | `RosettaExpression` hierarchy | `phero_rune_model::expr::Expr` | symbol heads |

Rows marked `*` use syntax or metamodel features the published 9.58.1
oracle lacks (see [Oracle caveats](#oracle-caveats)); in-tree conformance
fixtures cover them, and the oracle comparison normalizes them away.

## Scoping

Reproduced from `RosettaScopeProvider` (which extends Xtext's
`ImportedNamespaceAwareLocalScopeProvider`), in order:

1. Elements of the local file.
2. Explicit imports **in declaration order** — the first match wins;
   wildcards (`a.b.*`) and aliases (`import a.b.C as c`) are honoured.
3. A wildcard import of the file's **own namespace**, so files sharing a
   namespace reference each other unqualified.
4. The implicit wildcard import of the built-in `com.rosetta.model`
   namespace.
5. Fully qualified names, against the global index.

Scoping is kind-filtered: a `typeAlias calculation` and an
`annotation calculation` coexist in `com.rosetta.model` because type and
annotation references look in separate symbol spaces. A duplicate
definition *within* a kind is `E0523`.

### Expression symbols

`SymbolReference` heads inside conditions, function aliases, operations,
post-conditions and rule expressions resolve innermost first, mirroring
`RosettaScopeProvider.getSymbolParentScope`:

1. inline-function closure parameters;
2. the function scope: inputs, the output and the aliases — minus the
   output for non-post conditions, and minus an alias inside its own
   declaration;
3. the enclosing data type's (inherited) attributes for type conditions,
   the alias parameters for type-alias conditions, or the rule input type's
   attributes for rule expressions;
4. the file scope.

An unknown head is `E0520`. A dotted head (`Product.price`,
`com.rosetta.model.number`) resolves as a qualified name or a local
`Type.feature` chain. Operation assign paths (`set result -> price:`)
resolve too: the root must be the output or an alias, and each segment must
exist on the receiver type chain. Deliberately left unresolved: `->`
feature segments inside *expressions*, bare heads that resolve only through
the expected type (unqualified enum values, `metadata` attributes),
`ChoiceOperation` attributes, `switch` reference guards, and `to-enum`/`as`
targets, plus paths rooted at an alias (alias types are not inferred).

### Schemas and transform annotations

`schema Foo Format` and `[ingest X]`/`[enrich]`/`[projection X]` follow
main-branch Rune (9.58.1 has neither):

- **Transform references** resolve against the grammar's `SchemaOrFormat`
  scope: a `schema` element, or a `SerializationFormat` value written bare
  (`[projection JSON]`) or qualified. Both spellings carry the same
  `<enum FQN>.<VALUE>` reference; an unresolved one keeps the written name.
- **Schema formats** must be a `SerializationFormat` literal. A user enum
  named `SerializationFormat` shadows the built-in for its file.
- **Deprecation** (`W0580`) fires at every resolved reference to a
  `[deprecated]` element, in a pass after resolution, and never fails it.
- **Applicability**: the built-in `externalConfig` annotation is
  schema-only (`E0521` elsewhere), hardcoded like the Java validator.

Not modelled, because the information lives outside the model: the
`[externalConfig]` ↔ configuration-file sync checks, the CSV "tabular types
only" check, and deprecation of individual enum values inside expressions.

## Diagnostics

The codes are `phero-diagnostics` registry entries in the `rune.syntax`,
`rune.resolve` and `rune.lints` bands, so `pherolang explain <code>`
describes each one ([DIAGNOSTICS.md](DIAGNOSTICS.md)).

| Code | Meaning |
| --- | --- |
| `E0500` | syntax error |
| `E0520` | unknown type, super type, schema or serialization format, or expression symbol head |
| `E0521` | unknown annotation; `externalConfig` on a non-schema element |
| `E0522` | the annotation has no such attribute |
| `E0523` | duplicate definition within a kind |
| `E0524` | inheritance cycle |
| `E0525` | reference target of the wrong kind |
| `E0526` | unknown attribute (operation path, dispatch attribute, rule-source attribute) or enum value |
| `W0580` | reference to a `[deprecated]` element |

In a `.mox` compile, Rune diagnostics are routed to the `.rosetta` file
they belong to, tagged with its path.

## The Java oracle

`tools/rune-oracle-dumper` is a small Maven project on the published
`com.regnosys.rosetta.tests` artifact (9.58.1). It loads the built-in
`com.rosetta.model` resources like the Java test suite's `ModelHelper`,
parses the fixture files, resolves proxies, and dumps the resolved EMF
model as JSON. `scripts/rune/oracle_compare.py` maps the `RuneModel`
artifact from `pherolang ir --exact` back onto that dump's shape
(`legacy_shape`: every omitted default re-inflated, every tag mapped back),
normalizes both sides, and diffs them. Any fact the artifact dropped would
surface as a mismatch.

```sh
cargo build -p phero-cli
python3 scripts/rune/oracle_compare.py --goldens          # the committed oracle goldens
python3 scripts/rune/oracle_compare.py tests/rune/oracle/*.rosetta
```

It needs JDK 21 and Maven; the first run downloads the Maven dependency
tree. The fixtures are `tests/rune/oracle/*.rosetta` plus the multi-file
`*.multi/` groups, each with a committed golden. They must stay parseable by
9.58.1; a feature it lacks gets an in-tree conformance fixture
(`tests/rune/conformance/`) instead.

`scripts/ci-local.sh rune-oracle` is the deep gate: the oracle goldens, the
CDM 6.7.0 differential, and the CDM master snapshot. It is opt-in, never in
`all`, and nightly in CI; run it after any Rune parser, model or resolver
change ([GOLDENS.md](GOLDENS.md#the-rune-deep-gate)).

### Oracle caveats

9.58.1 versus current main, avoided by the oracle fixtures so the
comparison stays meaningful:

- identifiers reserved in 9.58.1 (`alias`, `enums`, `func`, `report`, ...)
  are legal in main;
- annotations on type aliases do not exist in 9.58.1;
- the `as` / `as-key` operators do not exist in 9.58.1;
- `with-meta` inside a type condition crashes 9.58.1 scoping;
- `required choice` / `optional choice` conditions parse differently;
- inline-function parameters sit *before* the bracket in 9.58.1
  (`filter a, b [a + b]`);
- `func extends`, `TransformAnnotation` and `Schema` do not exist in 9.58.1:
  `[ingest X]` parses there as an annotation reference, and the comparison
  normalizes the fields away;
- function dispatch parses in 9.58.1, but its function-scoped references
  fail to link unless the dispatch target's file is loaded into the same
  JVM (over the whole CDM differential they all link and match);
- single-letter names (`enum E:`) are rejected by the 9.58.1 grammar;
- `docReference for <path>` is rejected by 9.58.1; the in-tree
  `conformance/model/doc-ref-for-path` fixture covers it;
- the `[docReference ...]` tail keywords win over the greedy segment pairs
  on both sides;
- the "without left parameter" forms (`filter x`, `or x`) derive an
  implicit `item` in both models (`Expr::ImplicitVariable`);
- `Choice.getConditions()` returns a derived `one-of item` condition when a
  choice declares none; the artifact carries the same derived condition.

Type-alias conditions (RN20, pherolang#439) are compared for real: the
dumper emits them, and the `model-alias-conditions` golden pins them.

## CDM conformance

The oracle fixtures prove semantic parity on small files; the CDM suites
prove the toolchain digests the full published FINOS Common Domain Model:
~44k lines of Rune written by other people, with dispatch overloads, ingest
functions, regulatory bodies, and references to the external `fpml.*`
model.

| Pin | Value | Used for |
| --- | --- | --- |
| `MASTER_SHA` | `eb0eea955ef8409f034e1a9c28714d00a511a61a` | the golden snapshot |
| `LEGACY_TAG` | `6.7.0` | the Java-oracle differential |

`MASTER_SHA` lives in `scripts/rune/fetch-cdm.sh` and is mirrored in
`crates/phero-driver/tests/rune_cdm.rs`; the snapshot records it, and the
test refuses to compare across revisions.

```sh
scripts/rune/fetch-cdm.sh master            # the pinned SHA, a ~3 MB sparse checkout
scripts/rune/fetch-cdm.sh legacy            # the legacy tag
cargo test -p phero-driver --test rune_cdm  # skips visibly without the corpus
UPDATE_CDM_SNAPSHOT=1 cargo test -p phero-driver --test rune_cdm
```

The corpus caches under `target/cdm-corpus/<master|legacy>` (override with
`SIGIL_CDM_CACHE`). Fetching is idempotent, verifies the checked-out HEAD
against the pin, and writes the attribution `NOTICE.md` into the corpus.

### The golden snapshot

`tests/rune/cdm/master-snapshot.json` records, at `MASTER_SHA`: corpus
totals, per-file parse status, syntax diagnostics by code, resolution
diagnostics by code corpus-wide and per file, and element totals per kind
(builtins excluded). The test runs the analysis twice and asserts both
summaries agree before comparing. A regeneration diff is the exact
behavioural footprint of a change over the whole CDM; `parse.ok` dropping
without that being the intent is a regression. To re-pin, update both
`MASTER_SHA` copies, refetch with `--force`, regenerate, and commit the
snapshot diff with a rationale.

The corpus is **not** diagnostic-clean by design. At the pin all 145 files
parse, and resolution reports:

- **`E0520` × 3770** — the corpus references the external `fpml.*` model,
  which is not part of it, and expression symbols cascade from the missing
  types;
- **`E0523` × 30** — dispatch overloads (several `func`s sharing one name)
  collapse in the per-kind namespace, first wins;
- **`E0526` × 66** — mostly dispatch attributes missing on the winning
  overload's inputs, plus unknown attribute and enum-value references;
- **`E0525` × 2** — a reference target of the wrong kind.

### The Java-oracle differential

```sh
python3 scripts/rune/oracle_compare.py --cdm
```

The runner fetches the legacy corpus, removes the files that fail to parse,
applies the skip list, runs **both tools once over the whole comparable
workspace**, and compares per-file slices. Whole-corpus input is a
correctness requirement: 9.58.1 resolves cross-references only against the
resources loaded into the same JVM, so a per-file run reports false
mismatches.

| | |
| --- | --- |
| corpus files (CDM 6.7.0) | 99 |
| parse failures — reverse drift, excluded | 18 (printed by every run) |
| skip list | 0 |
| compared and matched | 81 / 81 |

**Reverse drift.** CDM 6.7.0 uses the 9.56-era `[synonym ... value "..."]`
qualifiers and `synonym source` declarations that main's grammar dropped.
9.58.1 still accepts them; the in-tree parser does not, by decision — newer
CDM replaced synonyms with ingest mappings.

**The skip list** (`CDM_SKIP_LIST`) maps a file to a reason string and is
empty; it exists so a future unfixable divergence gets an enumerated entry,
never a glob.

**Normalizations** (`normalize_cdm()`, shape-exact, applied to both sides):

- doc references are reduced recursively, including on function inputs;
- operation path segments are dropped (9.58.1 leaves cross-file segment
  chains unresolved); the assign root stays compared;
- constructor pair keys are dropped (9.58.1 cannot link them across files);
  pair values stay compared;
- the bare `condition X: one-of` form is rewritten to the grammatical
  `OneOf` over an implicit `item` on the Phero Lang side (20 sites);
- multi-line reference texts keep their last line (9.58.1 drags a preceding
  `//` comment into the text);
- annotation qualifier paths reduce to a `Path` marker;
- configuration roots compare as the bare target name.

Dispatch links are **not** normalized: whole-corpus, all 28 legacy dispatch
links resolve on the oracle side and match.

## Benchmarks

```sh
cargo bench -p phero-rune-resolve
```

Criterion benchmarks over the pipeline stages (`parse`, `lower`, `resolve`,
and the full `model` pipeline that `pherolang ir --exact` runs), on the
vendored rune-dsl "hero model" and a synthetic 7.3k-line model under
`crates/phero-rune-resolve/benches/data/`.

## License and attribution

The embedded built-in `.rosetta` files (`crates/phero-rune-resolve/builtin/`)
and the vendored grammar (`docs/rune/reference/`) come from the FINOS
rune-dsl project (Apache-2.0); never edit them except to re-sync upstream.
The CDM is distributed under the Community Specification License 1.0, whose
§1.2 requires attribution: the fetch script prints it and writes it into the
corpus, and the corpus is never committed — only the derived snapshot is.
