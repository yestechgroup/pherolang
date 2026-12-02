//! The Rune (`.rosetta`) bridge: the standalone `.rosetta` compile unit, and
//! `import sigil "<path>"` declarations → synthetic pherolang packages.
//!
//! The module is split by concern (RN12, closing pherolang#62):
//!
//! - [`compile`] — the standalone `.rosetta` compile unit (RN10):
//!   [`compile_rune`] over a host-gathered pool.
//! - `selection` — file selection, rules 1–4 below: the candidate pool,
//!   its parse, and the namespace closure.
//! - `lowering` — the mapping, rules 1–9 below: resolved Rune elements →
//!   phero-ir definitions and signature-only operations.
//! - `bodies` — the two function body targets of rule 8: the verbatim
//!   `"rosetta"` text and the checked `"rune"` statement body.
//! - `diagnostics` — routing: where each diagnostic belongs and what it
//!   blocks (`ImportOutcome`).
//!
//! This module documentation is the normative contract.
//!
//! A `.mox` package may import a Rune DSL (`.rosetta`) file. The driver is
//! filesystem-free: the host (CLI, test, language server) provides rosetta
//! source texts through [`crate::SigilImports`], keyed by the
//! **(mox path, import path)** pair exactly like
//! [`crate::SchemaImports`]. Besides the named file,
//! the host may provide additional candidate files (the CLI walks the named
//! file's directory for `*.rosetta` files); the driver selects the transitive
//! closure the named file actually needs, so extra candidates never leak into
//! the artifact.
//!
//! # Normative contract
//!
//! ## File selection
//!
//! 1. Every `ImportSchema` declaration with
//!    [`ImportKind::Sigil`](phero_syntax::ast::ImportKind::Sigil) names a
//!    rosetta file. Its text must be provided under
//!    `(mox path, decl.path)`; a missing entry is the error
//!    ``imported sigil '<path>' was not provided``.
//! 2. All provided entries of the compilation's mox files form the candidate
//!    pool; each is parsed once. Candidates that end up unselected are never
//!    diagnosed — an unrelated broken file next to the import must not block
//!    the model.
//! 3. The selected set is the namespace closure of the named files: start
//!    from the named files' namespaces; repeatedly add every pool file whose
//!    namespace is in the frontier (an `import a.b.*` contributes namespace
//!    `a.b`; an `import a.b.C` contributes `a.b`), and so on transitively. A
//!    file's own namespace is always in its frontier, so same-namespace
//!    siblings of selected files are included (rosetta files of one namespace
//!    reference each other unqualified). Duplicate selection (same namespace
//!    and same text — e.g. two `.mox` files importing the same rosetta
//!    project) keeps the first occurrence.
//! 4. The selected files go to `phero_rune_resolve::resolve` in one call (sigil
//!    prepends its builtins automatically). Parse and resolution diagnostics
//!    map to pherolang diagnostics tagged with the rosetta entry's key path;
//!    any ERROR severity fails the namespace carrying it: that namespace's
//!    package is dropped and every declaring file whose import targets it
//!    loses its model. An import whose rosetta file failed to parse names no
//!    namespace — only its declaring file's model drops. Both shapes are
//!    carried by the structured `ImportOutcome` (origins, failed
//!    namespaces, per-file blocking) the callers consume.
//!
//! ## Mapping
//!
//! 1. **Namespaces → synthetic packages.** One pherolang package per rosetta
//!    namespace, appearing in `Model.packages` after every declared `.mox`
//!    package; namespaces in first-appearance order across the compilation's
//!    import declarations (file order, then declaration order, then
//!    selection order). The same namespace across files merges into one
//!    package. A synthetic package name colliding with a declared `.mox`
//!    package name is an error naming both sources. A namespace is emitted
//!    even when every element in it is skipped (an empty synthetic package
//!    keeps the emission rule trivial); the builtin namespace is the one
//!    exception (rule 6).
//! 2. **`Data` (non-choice) → `ClassDef`.** Attributes → attribute features
//!    (the attribute `definition` → the feature description). `Cardinality`
//!    maps verbatim (`min` → lower, `Finite(n)`/`Unbounded` → upper);
//!    sigil's parser fills `(0..1)` for the implicit choice-option form and
//!    requires explicit cardinalities elsewhere, so no default is invented
//!    here. `super_type` → `ClassDef.extends`. `is_override` attributes
//!    lower as ordinary features. Conditions, annotation references, labels,
//!    rule references, and doc references are **skipped in v1**.
//! 3. **`Data` with `is_choice` → `InterfaceDef`** named by the choice
//!    (choice options do not survive: a pherolang interface declares no
//!    features, and a choice's `super_type` is skipped for the same reason —
//!    `InterfaceDef` has no extends). Data types whose `super_type` resolves
//!    to a choice reference the interface via `extends` (pherolang classes may
//!    extend interfaces).
//! 4. **`Enumeration` → `EnumDef`.** Values in declaration order with
//!    synthesized integer values `0..n-1` (pherolang enums require ints);
//!    `display` → the literal's `as` label; `definition` → description. An
//!    enum `super_type` is skipped (`EnumDef` has no extends).
//! 5. **`TypeAlias` → `DatatypeDef`** (`type X wraps <target>`). When the
//!    target maps to a pherolang primitive, the datatype wraps it
//!    (`platform`); otherwise the datatype is opaque. Type parameters and
//!    alias conditions (resolved since RN20) are skipped in v1, like
//!    `Data` conditions (rule 2).
//! 6. **Builtin mapping.** The `com.rosetta.model` builtin namespace lowers
//!    to primitives: `boolean` → `boolean`, `string` → `String`, `int` →
//!    `int`, `number` → `double`, `date` → `date`. Every other builtin
//!    basicType/recordType/typeAlias without a pherolang primitive counterpart
//!    (`time`, `pattern`, the `dateTime`/`zonedDateTime` family, and
//!    `calculation`, which keeps wrapping `string`) lowers to an **opaque
//!    `DatatypeDef`** in the `com.rosetta.model` package so references
//!    resolve; the builtin `SerializationFormat` enum lowers like any
//!    enumeration. Builtin `library function` and `annotation` declarations
//!    are skipped. The `com.rosetta.model` package is emitted **only when
//!    something from it is actually referenced** by lowered content, keeping
//!    artifacts minimal.
//! 7. **Skipped elements** (v1): `Rule`, `Report`, `ExternalRuleSource`,
//!    `Schema`, `Body`, `Corpus`, `Segment`, `MetaType`, and `Annotation`
//!    declarations. References to skipped kinds (e.g. an attribute typed by
//!    a rule) are sigil resolution errors (`E0106`), which surface as
//!    blocking pherolang diagnostics; the lowering fills a placeholder type
//!    for them (the model is discarded whenever any error exists).
//! 8. **`Function` / `LibraryFunction` → `Package::functions`.** User
//!    namespace functions lower to signature-only pherolang operations
//!    ([`phero_ir::Operation`], wire contract rule 15): `inputs` → parameters
//!    (an input's cardinality becomes the parameter's `multiplicity`; the
//!    required `(1..1)` stays unset, the domain-operation convention), the
//!    `output` → the return type **and the output's cardinality → the
//!    operation's `return_multiplicity`** (the same `optional_multiplicity`
//!    rule: `(0..1)`/`(0..*)` and every other non-`(1..1)` cardinality lower
//!    verbatim so call sites and backends see the multi-valued return
//!    shape; `(1..1)` stays unset, the single-valued convention), and
//!    `definition` → the description.
//!    A `library function` lowers the same way (`is_array` parameters carry
//!    a `0..*` multiplicity; its return carries no cardinality in the sigil
//!    AST, so the return multiplicity always stays unset). A function without an output cannot become an
//!    operation — pherolang operations always return — so it is skipped with
//!    a **warning** diagnostic naming it. The declaration's complete Rune
//!    source is embedded **ends-trimmed** verbatim as the body target
//!    **`"rosetta"`**: sigil element spans consume trailing whitespace, so
//!    the lowering trims the slice's trailing whitespace (the same
//!    ends-trimmed convention as `when` conditions and `cedar` policy
//!    bodies) while interior indentation survives byte-exact. Builtin
//!    (`com.rosetta.model`) functions
//!    stay skipped — rule 6 keeps that namespace minimal. Functions are not
//!    types: they never join the `.mox`-side resolution namespace, so an
//!    attribute typed by a function remains an `E0106` sigil error. Sigil
//!    resolution already rejects duplicate function names within a kind.
//!
//!    **Statement bodies (the `"rune"` target, RUNE-BODIES stage 1).** A
//!    function carrying statements — a dispatch head, or any non-empty
//!    `conditions`/`post_conditions`/`shortcuts`/`operations` collection —
//!    additionally lowers them into one **`"rune"`** body beside the
//!    verbatim text: the dispatch head's `(attr: Enum->VALUE)` becomes the
//!    leading synthetic **pre** guard `attr == VALUE`, named after the
//!    head's value (dispatch lowers to branching inside one operation —
//!    per-branch operations are a non-goal); `condition`s become pre guards
//!    and `post-condition`s post guards, in written order; `alias`es become
//!    bindings; `set`/`add` statements become steps. Every expression slot
//!    lowers **directly into a phero-expr tree** — never through source
//!    text — spanned with its statement (`.` navigation, `==`, `&&`,
//!    `true`/`false`, `if c { t } else { e }`, `param => body`,
//!    `.size()/.sum()/.first()/.filter/.map`), and the whole body is
//!    type-checked as trees by `phero_expr::body::check_typed_body` against
//!    the fully lowered namespace context (types lower before functions for
//!    exactly this): **pre guards** see the inputs plus the head's value bound as
//!    an enum-typed name (the machine-state precedent) and must be
//!    boolean; **binding *i*** sees the inputs and bindings `0..i`; and
//!    **steps** see the inputs and every binding, assigning the output
//!    slot or a binding through the `->` path (`set` unifies exactly with
//!    the slot type, `add` appends the element type of a list-valued
//!    slot); **post guards** additionally see the output slot by its
//!    written name — the sigil AST's rule that non-post conditions cannot
//!    see the output, post-conditions see everything (outputs carry names,
//!    and the `set` root in the grammar IS that name). A `LibraryFunction`
//!    has no statement fields in the sigil AST, so `"rune"` never appears
//!    for one. **Deferral contract:** when a statement fragment has no
//!    phero-expr form (the deferral set: `docs/RUNE-BODIES.md`) or the body
//!    fails its typecheck, NO `"rune"` body is attached and ONE warning
//!    names the function and the failing slot, spanned at the failing
//!    statement; the `"rosetta"` text and the operation itself are
//!    untouched, and the backend keeps its stub. Typecheck failure is a
//!    warning, never a compile error. The checked trees are printed once
//!    for the wire by the canonical printer (`phero_expr::print`, faithful:
//!    a re-parse reads back the checked trees), and the serialized body is
//!    `serde_json` of the `phero_expr::body::RuneBody` shape, byte-pinned
//!    by phero-expr's `tests/body.rs`; phero-ir never depends on phero-expr
//!    (rule 15).
//! 9. **Type references.** Sigil fills `TypeRef.resolved` element ids; the
//!    lowering maps each resolved element to the pherolang equivalent
//!    (`Class`/`Interface`/`Enum`/`Datatype`) qualified with the element's
//!    namespace package, or to the mapped primitive. Unresolved references
//!    are already sigil errors (`E0101`); no duplicate diagnostic is
//!    emitted. Only the **user** namespaces join the `.mox`-side resolution
//!    namespace: `com.rosetta.model` does not, so a `.mox` reference to
//!    `number` or `time` stays an unknown-type error (the coinciding
//!    `string`/`int`/`boolean`/`date` resolve as the pherolang primitives they
//!    always were).
//!
//! Everything lowered is ordinary `Model` content: downstream resolution
//! (the importing package's bare/qualified name rules see the synthetic
//! packages), `.actor` capability targets, `.ddd` designs, and backends work
//! on it unchanged.

pub(crate) mod bodies;
pub mod compile;
pub(crate) mod diagnostics;
pub(crate) mod lowering;
pub(crate) mod selection;

use std::collections::{BTreeSet, HashSet};

use phero_rune_model::ModelFile;
use phero_syntax::ast as mox;
use phero_syntax::Span;

pub use compile::{compile_rune, RuneCompilation, RuneSelection};
pub(crate) use diagnostics::{DiagnosticOrigin, ImportOutcome};

use crate::diagnostic::Diagnostic;
use crate::lower::DomainPackage;
use diagnostics::sigil_diagnostic;
use lowering::Lowerer;
use selection::{close, not_provided, parse_candidate, Candidate};

/// The builtin library namespace sigil implicitly wildcard-imports into
/// every model. Its elements map to pherolang primitives where counterparts
/// exist (rule 6); everything else it declares lowers to opaque datatypes in
/// the synthetic `com.rosetta.model` package, which is emitted only when
/// referenced.
pub(crate) const BUILTIN_NAMESPACE: &str = "com.rosetta.model";

/// Lowers every `import sigil` declaration of the compilation into an
/// `ImportOutcome`.
///
/// `files` are the compilation's `(mox path, parsed ast)` pairs in input
/// order; `declared` names every declared `.mox` package as
/// `(package name, declaring mox path)` for collision errors; `provided`
/// carries the rosetta texts (see [`crate::SigilImports`] — an empty map
/// leaves every declaration unsatisfied).
pub(crate) fn compile_sigil_imports(
    files: &[(&str, &mox::Model)],
    declared: &[(&str, &str)],
    provided: &crate::SigilImports,
) -> ImportOutcome {
    // The import declarations in compilation order; the first one anchors
    // import-level errors (namespace collisions) that have no tighter span,
    // and its file owns the synthetic packages.
    let mut decls: Vec<(&str, &mox::ImportSchemaDecl)> = Vec::new();
    for (path, ast) in files {
        for declaration in &ast.declarations {
            if let mox::Decl::ImportSchema(decl) = declaration {
                if decl.kind == mox::ImportKind::Sigil {
                    decls.push((*path, decl));
                }
            }
        }
    }
    let anchor = decls
        .first()
        .map(|(path, decl)| ((*path).to_string(), decl.span))
        .unwrap_or_else(|| (String::new(), Span::from(0..0)));
    let owner = decls.first().map(|(path, _)| (*path).to_string());

    // Parse the candidate pool once per (mox path, entry key). Only selected
    // candidates report diagnostics.
    let mox_paths: HashSet<&str> = files.iter().map(|(path, _)| *path).collect();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    for (mox_path, import_path, text) in provided.entries() {
        if !mox_paths.contains(mox_path.as_str()) || !seen.insert((mox_path, import_path)) {
            continue;
        }
        candidates.push(parse_candidate(mox_path, import_path, text));
    }

    // The named files: the entry keyed (mox path, decl.path) per declaration.
    // A named file reports its parse diagnostics even when nothing could be
    // parsed — it is what the import asked for. Parsed imports record the
    // namespace their declaring file depends on; unparseable ones record an
    // outright import failure (no namespace exists to attribute them to).
    let mut named: Vec<usize> = Vec::new();
    let mut diagnostics: Vec<(DiagnosticOrigin, Diagnostic)> = Vec::new();
    let mut failed_imports: BTreeSet<(String, String)> = BTreeSet::new();
    let mut dependencies: Vec<(String, String)> = Vec::new();
    for (path, decl) in &decls {
        match candidates
            .iter()
            .position(|candidate| candidate.mox_path == *path && candidate.key == decl.path)
        {
            Some(index) => {
                named.push(index);
                if let Some(file) = &candidates[index].file {
                    dependencies.push(((*path).to_string(), file.namespace.clone()));
                } else {
                    failed_imports.insert(((*path).to_string(), decl.path.clone()));
                    diagnostics.extend(candidates[index].diagnostics.iter().map(
                        |(_, diagnostic)| {
                            (
                                DiagnosticOrigin::Content {
                                    path: decl.path.clone(),
                                },
                                diagnostic.clone(),
                            )
                        },
                    ));
                }
            }
            None => diagnostics.push((
                DiagnosticOrigin::DeclaringFile {
                    path: (*path).to_string(),
                },
                not_provided(decl),
            )),
        }
    }

    // The namespace closure of the named files (see the module contract).
    let selected = close(&candidates, &named);

    // Selected candidates report their parse diagnostics; an error fails
    // the candidate's namespace.
    let mut failed_namespaces: BTreeSet<String> = BTreeSet::new();
    for &index in &selected {
        let candidate = &candidates[index];
        let namespace = candidate.file.as_ref().map(|file| file.namespace.clone());
        for (_, diagnostic) in &candidate.diagnostics {
            if diagnostic.is_error() {
                failed_namespaces.extend(namespace.iter().cloned());
            }
            diagnostics.push((
                DiagnosticOrigin::Content {
                    path: candidate.key.clone(),
                },
                diagnostic.clone(),
            ));
        }
    }

    // Resolve the selected files in one call (sigil prepends builtins).
    let files_for_resolution: Vec<ModelFile> = selected
        .iter()
        .filter_map(|&index| candidates[index].file.clone())
        .collect();
    let resolution = phero_rune_resolve::resolve(files_for_resolution);
    for diagnostic in &resolution.diagnostics {
        // The model path stays as help, because a resolution error's span
        // is often in another file.
        let span = diagnostic.span.map(|span| Span::from(span.start..span.end));
        let mapped = sigil_diagnostic(
            diagnostic.severity,
            &diagnostic.code,
            &diagnostic.message,
            span,
        )
        .with_help(format!("in {} (at {})", diagnostic.file, diagnostic.path));
        if mapped.is_error() {
            // The diagnostic's file is the rosetta key: every selected
            // namespace carrying that key fails (the key is shared when
            // several mox files import the same path).
            for &index in &selected {
                if candidates[index].key == diagnostic.file {
                    if let Some(file) = &candidates[index].file {
                        failed_namespaces.insert(file.namespace.clone());
                    }
                }
            }
        }
        diagnostics.push((
            DiagnosticOrigin::Content {
                path: diagnostic.file.clone(),
            },
            mapped,
        ));
    }

    let mut lowerer = Lowerer::new(
        &resolution,
        // The retained rosetta text per selected parsed file, keyed by the
        // file's name (the candidate key) — verbatim function bodies slice
        // it. Duplicate selection keeps the first occurrence, and so does
        // this map.
        selected
            .iter()
            .filter_map(|&index| {
                let candidate = &candidates[index];
                candidate
                    .file
                    .as_ref()
                    .map(|file| (file.name.as_str(), candidate.text.as_str()))
            })
            .collect(),
    );
    lowerer.register_builtins();
    // The resolved copies of the selected files (sigil fills the resolved
    // element ids on its own files, not the caller's).
    let selected_files: Vec<&ModelFile> = resolution.user_files().iter().collect();
    lowerer.collect_namespaces(&selected_files);
    lowerer.lower_elements(&selected_files);
    // Lowering warnings route like content diagnostics: rosetta-keyed,
    // never blocking.
    for (path, diagnostic) in lowerer.warnings.drain(..) {
        diagnostics.push((DiagnosticOrigin::Content { path }, diagnostic));
    }
    // The user namespaces double as resolution packages for the `.mox`
    // declarations (bare and qualified references into the synthetic
    // packages resolve through the union namespace). Failed namespaces stay
    // out: their content is dropped, so referencing declarations must not
    // resolve against it.
    let namespaces: Vec<DomainPackage> = lowerer
        .order
        .iter()
        .filter(|namespace| {
            *namespace != BUILTIN_NAMESPACE && !failed_namespaces.contains(*namespace)
        })
        .map(|namespace| DomainPackage {
            name: (*namespace).clone(),
            kinds: lowerer
                .namespace_kinds
                .get(namespace)
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    let packages = lowerer.finish(declared, &anchor, &failed_namespaces, &mut diagnostics);
    ImportOutcome {
        packages,
        owner,
        namespaces,
        diagnostics,
        failed_namespaces,
        failed_imports,
        dependencies,
    }
}
