//! The lowering pipelines: the single-file compile, the all-or-nothing
//! multi-file compile, the per-file union compile behind the artifact
//! surfaces, and the `.actor` engine that originated the per-surface
//! engine shape.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use phero_diagnostics::actor::E_DUPLICATE_ACTOR_NAME;
use phero_diagnostics::domain::{
    E_DUPLICATE_DECLARATION, E_DUPLICATE_PACKAGE, E_IMPORTED_FILE_NOT_PROVIDED,
    E_INVALID_TARGET_BODY, E_MISSING_PACKAGE, E_UNKNOWN_BODY_TARGET,
};
use phero_expr::TypeContext;
use phero_ir as ir;
use phero_syntax::ast as mox;
use phero_syntax::Span;

use crate::conditions::{check_pending_conditions, PendingCondition};
use crate::ddd::NounClassification;
use crate::diagnostic::Diagnostic;
use crate::pipeline;
use crate::rune::{DiagnosticOrigin, ImportOutcome};

use super::actors::{
    detect_actor_cycles, lower_actors, resolve_via_memberships, validate_actor_delegations,
    validate_actor_delegations_union, validate_actor_never_both, validate_actor_never_both_union,
    validate_actor_obligations, validate_actor_self_narrowing, validate_actor_self_narrowing_union,
    validate_capability_coverage,
};
use super::classes::{
    detect_inheritance_cycles, lower_class, lower_datatype, lower_enum, lower_interface,
    lower_register, validate_opposites,
};
use super::imports::{import_class_def, SchemaImport};
use super::vocabulary::lower_vocabulary;
use super::vocabulary::primitive_facet_type;
use super::*;

/// The per-target backends known to the driver, in warning-message order.
/// `expr` is the Tier-2 pseudo-target holding the neutral expression
/// language (the Rust backend lowers it; see `docs/EXPRESSIONS.md`).
pub(crate) const KNOWN_TARGETS: [&str; 4] = ["rust", "csharp", "java", "expr"];

/// Lowers target-tagged bodies into a verbatim `target -> code` map,
/// warning on unknown target names, erroring on duplicates, and erroring on
/// the `rust` + `expr` conflict (one operation, one body language).
pub(crate) fn lower_target_bodies(
    bodies: &[mox::TargetBody],
    source: &str,
    subject: &str,
    diags: &mut Vec<Diagnostic>,
) -> BTreeMap<String, String> {
    let mut lowered = BTreeMap::new();
    let mut spans: BTreeMap<String, Span> = BTreeMap::new();
    for body in bodies {
        if !KNOWN_TARGETS.contains(&body.target.text.as_str()) {
            diags.push(
                Diagnostic::warning(
                    format!(
                        "unknown target '{}' (known: {})",
                        body.target.text,
                        KNOWN_TARGETS.join(", ")
                    ),
                    Some(body.target.span),
                )
                .numbered(E_UNKNOWN_BODY_TARGET),
            );
        }
        if lowered
            .insert(
                body.target.text.clone(),
                body_text(source, body.span).to_string(),
            )
            .is_some()
        {
            diags.push(
                Diagnostic::error(
                    format!("duplicate target body '{}' for {subject}", body.target.text),
                    Some(body.target.span),
                )
                .numbered(E_INVALID_TARGET_BODY),
            );
        }
        spans.insert(body.target.text.clone(), body.target.span);
    }
    if lowered.contains_key("rust") && lowered.contains_key("expr") {
        diags.push(
            Diagnostic::error(
                "conflicting bodies for targets rust and expr",
                spans.get("expr").copied(),
            )
            .numbered(E_INVALID_TARGET_BODY),
        );
    }
    lowered
}

/// One `.mox` source of a multi-file compilation: its path, source, parsed
/// AST (when parseable), and the file's own parse diagnostics.
pub(crate) struct MultiFile<'a> {
    /// The file's path (tags diagnostics; locates `vocab/` snapshots).
    pub path: &'a str,
    /// The file's full source text.
    pub source: &'a str,
    /// The parsed AST, `None` when nothing could be produced.
    pub ast: Option<&'a mox::Model>,
    /// The file's own parse diagnostics.
    pub parse_diagnostics: &'a [Diagnostic],
}

/// The multi-file outcome: the model (or `None` when blocked) plus every
/// file's diagnostics, each tagged with its file path, and the tagged
/// diagnostics of the compilation's `import rune` declarations.
pub(crate) type MultiOutcome = (
    Option<ir::Model>,
    Vec<(String, Diagnostic)>,
    Vec<(String, Diagnostic)>,
);

/// One file's declared namespace: what [`index_declarations`] collects
/// before anything lowers.
struct DeclaredNames<'a> {
    /// The kind of every declared name, `import schema` names included.
    kinds: HashMap<String, TopKind>,
    /// The enum declarations that own their name (a duplicate is reported
    /// and left out).
    enums: Vec<&'a mox::EnumDecl>,
    /// The file's validated `import schema` declarations.
    schemas: Vec<SchemaImport>,
}

/// The `missing package` diagnostic every pipeline reports for a file
/// without a package clause.
fn missing_package() -> Diagnostic {
    Diagnostic::error("missing `package` declaration", None)
        .numbered(E_MISSING_PACKAGE)
        .with_help("add a package clause at the top of the file, e.g. `package com.example.model`")
}

/// Indexes one file's package namespace: reports duplicate declarations and
/// registers the file's `import schema` declarations as nominal classes
/// (alias or file stem, collision-checked against the declared names).
fn index_declarations<'a>(
    path: &str,
    ast: &'a mox::Model,
    imports: &crate::DomainImports,
    diags: &mut Vec<Diagnostic>,
) -> DeclaredNames<'a> {
    let mut kinds: HashMap<String, TopKind> = HashMap::new();
    let mut enums: Vec<&mox::EnumDecl> = Vec::new();
    for decl in &ast.declarations {
        let (kind, name) = match decl {
            mox::Decl::Class(decl) => (TopKind::Class, &decl.name),
            mox::Decl::Register(decl) => (TopKind::Class, &decl.name),
            mox::Decl::Interface(decl) => (TopKind::Interface, &decl.name),
            mox::Decl::Enum(decl) => (TopKind::Enum, &decl.name),
            mox::Decl::Datatype(decl) => (TopKind::Datatype, &decl.name),
            mox::Decl::Vocabulary(decl) => (TopKind::Vocabulary, &decl.name),
            mox::Decl::Actors(decl) => (TopKind::Actors, &decl.name),
            // Import-schema names join the namespace below, collision-checked.
            mox::Decl::Annotation(_) | mox::Decl::ImportSchema(_) => continue,
        };
        if kinds.contains_key(&name.text) {
            diags.push(
                Diagnostic::error(
                    format!("duplicate declaration of '{}'", name.text),
                    Some(name.span),
                )
                .numbered(E_DUPLICATE_DECLARATION)
                .with_help(format!(
                    "'{0}' is already declared in this package",
                    name.text
                )),
            );
        } else {
            kinds.insert(name.text.clone(), kind);
            if let mox::Decl::Enum(decl) = decl {
                enums.push(decl);
            }
        }
    }
    let schemas = collect_schema_imports(path, ast, &imports.schemas, &kinds, diags);
    for import in &schemas {
        kinds.insert(import.name.clone(), TopKind::Class);
    }
    DeclaredNames {
        kinds,
        enums,
        schemas,
    }
}

/// Lowers one file's vocabulary declarations in source order. Snapshots
/// resolve against the file's own directory.
fn lower_file_vocabularies(
    path: &str,
    ast: &mox::Model,
    imports: &crate::DomainImports,
    diags: &mut Vec<Diagnostic>,
) -> Vec<ir::VocabularyDef> {
    let base_dir = Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut defs = Vec::new();
    let mut files = None;
    for decl in &ast.declarations {
        if let mox::Decl::Vocabulary(decl) = decl {
            let files = files.get_or_insert_with(|| imports.vocab.resolve(&base_dir));
            defs.extend(lower_vocabulary(decl, &base_dir, files, diags));
        }
    }
    defs
}

impl<'a> PrepMaps<'a> {
    /// The maps of no file, filled by [`PrepMaps::add_file`].
    fn empty() -> Self {
        PrepMaps {
            enum_decls: HashMap::new(),
            vocab_keys: HashMap::new(),
            vocab_key_facet_types: HashMap::new(),
        }
    }

    /// Adds one file's constraint-prep facts, keyed by its package, so enum
    /// closure checks and vocabulary key-facet family checks work for
    /// cross-package attribute types too.
    fn add_file(
        &mut self,
        package: &'a str,
        ast: &'a mox::Model,
        enums: &[&'a mox::EnumDecl],
        vocabularies: &'a [ir::VocabularyDef],
    ) {
        for decl in enums {
            self.enum_decls
                .insert((package, decl.name.text.as_str()), decl);
        }
        for def in vocabularies {
            self.vocab_keys.insert(
                (package, def.name.as_str()),
                def.entries.iter().map(|entry| entry.key.as_str()).collect(),
            );
        }
        for decl in &ast.declarations {
            let mox::Decl::Vocabulary(decl) = decl else {
                continue;
            };
            let key_type = decl
                .key
                .as_ref()
                .and_then(|key| decl.facets.iter().find(|facet| facet.name.text == key.text))
                .and_then(|facet| primitive_facet_type(&facet.type_ref));
            if let Some(primitive) = key_type {
                self.vocab_key_facet_types
                    .insert((package, decl.name.text.as_str()), primitive);
            }
        }
    }
}

/// One file's declarations, lowered. The class and actors records stay
/// outside the package until the cross-declaration passes have read them
/// ([`LoweredFile::join`]).
struct LoweredFile {
    package: ir::Package,
    classes: Vec<ClassRecord>,
    actors: Vec<ActorsRecord>,
    pending: Vec<PendingCondition>,
}

/// Lowers one file's declarations in source order against `scope`.
fn lower_declarations(
    file: &MultiFile<'_>,
    ast: &mox::Model,
    package: &str,
    scope: &Scope<'_>,
    prep: &PrepMaps<'_>,
    diags: &mut Vec<Diagnostic>,
) -> LoweredFile {
    let mut out = ir::Package::new(package.to_string());
    out.description = ast.package.as_ref().and_then(|decl| decl.doc.clone());
    let mut classes: Vec<ClassRecord> = Vec::new();
    let mut actors: Vec<ActorsRecord> = Vec::new();
    let mut pending: Vec<PendingCondition> = Vec::new();
    for decl in &ast.declarations {
        match decl {
            mox::Decl::Actors(decl) => {
                let (record, conditions) =
                    lower_actors(decl, file.source, file.path, scope, None, diags);
                actors.push(record);
                pending.extend(conditions);
            }
            mox::Decl::Annotation(annotation) => out.annotations.push(ir::Annotation {
                source: annotation.value.clone(),
                details: Default::default(),
            }),
            mox::Decl::Enum(decl) => out.enums.push(lower_enum(decl, diags)),
            mox::Decl::Datatype(decl) => {
                out.datatypes.push(lower_datatype(decl, file.source, diags))
            }
            mox::Decl::Interface(decl) => out.interfaces.push(lower_interface(decl)),
            mox::Decl::Class(decl) => classes.push(lower_class(
                decl,
                file.source,
                file.path,
                package,
                scope,
                prep,
                diags,
            )),
            mox::Decl::Register(decl) => classes.push(lower_register(
                decl,
                file.source,
                file.path,
                package,
                scope,
                prep,
                diags,
            )),
            // Vocabularies lowered before any class; imports lower as
            // nominal classes after the declared ones.
            mox::Decl::Vocabulary(_) | mox::Decl::ImportSchema(_) => {}
        }
    }
    LoweredFile {
        package: out,
        classes,
        actors,
        pending,
    }
}

impl LoweredFile {
    /// Assembles the file's package once the cross-declaration passes are
    /// done: the declared classes (operations move into the def first), then
    /// the imported schemas as nominal classes in import order, then the
    /// vocabularies and the inline actors blocks. Feature ids are assigned
    /// by `ClassDef::new` in declaration order; reassigning keeps them in
    /// sync with the final feature lists.
    fn join(self, schemas: &[SchemaImport], vocabularies: Vec<ir::VocabularyDef>) -> ir::Package {
        let mut package = self.package;
        for mut class in self.classes {
            class.def.operations = std::mem::take(&mut class.operations);
            package.classes.push(class.def);
        }
        package.classes.extend(schemas.iter().map(import_class_def));
        package.vocabularies = vocabularies;
        package
            .actors
            .extend(self.actors.into_iter().map(|record| record.def));
        for class in &mut package.classes {
            class.assign_feature_ids();
        }
        package
    }
}

/// Fully type-checks every `when` condition against its capability's class
/// (docs/EXPRESSIONS.md) and fills the delegation tenants. `model` must be
/// the complete class universe, synthetic Rune packages included.
fn check_model_conditions(
    model: &mut ir::Model,
    pending: &[PendingCondition],
) -> Vec<(String, Diagnostic)> {
    let context = TypeContext::from_model(model);
    let diagnostics = check_pending_conditions(pending, &context);
    for package in &mut model.packages {
        for block in &mut package.actors {
            fill_delegation_tenants(block, &context);
        }
    }
    diagnostics
}

/// A multi-file compilation between its phases: [`Union::index`] builds the
/// shared namespace, [`Union::import_rune`] adds the synthetic packages, and
/// [`Union::lower`] produces the assembled model. [`compile_multi`] and
/// [`compile_union_per_file`] run the same phases and differ only in how
/// they route diagnostics and what an error blocks.
struct Union<'a> {
    files: &'a [MultiFile<'a>],
    /// Each file's own diagnostics, in input order.
    buckets: Vec<Vec<Diagnostic>>,
    /// The resolution namespace: every declared package in file order, then
    /// the synthetic Rune packages.
    packages: Vec<DomainPackage>,
    /// Each file's index into `packages` — and into the lowered model's
    /// packages. `None` for a file that has nothing to lower.
    file_package: Vec<Option<usize>>,
    /// Each file's winning enum declarations.
    enums: Vec<Vec<&'a mox::EnumDecl>>,
    /// Each file's `import schema` declarations.
    schemas: Vec<Vec<SchemaImport>>,
}

/// What [`Union::lower`] produces.
struct LoweredUnion {
    /// Every package: the declared ones at their file's package index, then
    /// the synthetic Rune packages.
    model: ir::Model,
    /// The cross-file passes' diagnostics, each tagged with its file.
    tagged: Vec<(String, Diagnostic)>,
}

impl<'a> Union<'a> {
    /// Indexes every file's package. Every file joins the union namespace —
    /// including files with a duplicate package name (the duplicate errors
    /// on the later file, but its unique declarations still resolve for the
    /// remaining diagnostics).
    fn index(files: &'a [MultiFile<'a>], imports: &crate::DomainImports) -> Self {
        let mut union = Union {
            files,
            buckets: files
                .iter()
                .map(|file| file.parse_diagnostics.to_vec())
                .collect(),
            packages: Vec::new(),
            file_package: vec![None; files.len()],
            enums: files.iter().map(|_| Vec::new()).collect(),
            schemas: files.iter().map(|_| Vec::new()).collect(),
        };
        for (index, file) in files.iter().enumerate() {
            let bucket = &mut union.buckets[index];
            let Some(ast) = file.ast else {
                continue; // parse diagnostics already reported; nothing to lower
            };
            let Some(package_decl) = &ast.package else {
                bucket.push(missing_package());
                continue;
            };
            let name = package_decl.name.full_name();
            if union.packages.iter().any(|package| package.name == name) {
                bucket.push(
                    Diagnostic::error(
                        format!("duplicate package '{name}'"),
                        Some(package_decl.name.span),
                    )
                    .numbered(E_DUPLICATE_PACKAGE)
                    .with_help(
                        "each file must declare a distinct package; rename one package or merge \
                         the files",
                    ),
                );
            }
            let declared = index_declarations(file.path, ast, imports, bucket);
            union.enums[index] = declared.enums;
            union.schemas[index] = declared.schemas;
            union.file_package[index] = Some(union.packages.len());
            union.packages.push(DomainPackage {
                name,
                kinds: declared.kinds,
            });
        }
        union
    }

    /// Every file that declares a package: its input index, its package
    /// index, the file, and its AST.
    fn declaring(
        &self,
    ) -> impl Iterator<Item = (usize, usize, &'a MultiFile<'a>, &'a mox::Model)> + '_ {
        self.files
            .iter()
            .enumerate()
            .filter_map(|(index, file)| Some((index, self.file_package[index]?, file, file.ast?)))
    }

    /// Lowers the compilation's `import rune` declarations into synthetic
    /// packages (one per rosetta namespace). The namespaces that lowered
    /// join the union namespace, so every file's declarations can reference
    /// the imported types bare or qualified; failed namespaces stay out.
    fn import_rune(&mut self, imports: &crate::DomainImports) -> ImportOutcome {
        let sources: Vec<(&str, &mox::Model)> = self
            .declaring()
            .map(|(_, _, file, ast)| (file.path, ast))
            .collect();
        let declared: Vec<(&str, &str)> = self
            .declaring()
            .map(|(_, package, file, _)| (self.packages[package].name.as_str(), file.path))
            .collect();
        let mut outcome = crate::rune::compile_rune_imports(&sources, &declared, &imports.rune);
        self.packages
            .extend(std::mem::take(&mut outcome.namespaces));
        outcome
    }

    /// Lowers every file against the union namespace, runs the cross-file
    /// passes, and assembles the model. `rune_packages` follow the declared
    /// packages.
    fn lower(
        &mut self,
        imports: &crate::DomainImports,
        rune_packages: Vec<ir::Package>,
    ) -> LoweredUnion {
        // Vocabularies must be known before any class lowers.
        let mut vocabularies: Vec<Vec<ir::VocabularyDef>> =
            self.files.iter().map(|_| Vec::new()).collect();
        let declaring: Vec<_> = self.declaring().collect();
        for &(index, _, file, ast) in &declaring {
            vocabularies[index] =
                lower_file_vocabularies(file.path, ast, imports, &mut self.buckets[index]);
        }
        let mut prep = PrepMaps::empty();
        for &(index, package, _, ast) in &declaring {
            prep.add_file(
                &self.packages[package].name,
                ast,
                &self.enums[index],
                &vocabularies[index],
            );
        }

        let scope = Scope::Domains {
            packages: &self.packages,
        };
        let mut packages: Vec<(usize, ir::Package)> = Vec::new();
        let mut classes: Vec<ClassRecord> = Vec::new();
        let mut actors: Vec<ActorsRecord> = Vec::new();
        let mut pending: Vec<PendingCondition> = Vec::new();
        // The record counts of each file, to hand the records back after the
        // passes that read them all.
        let mut counts: Vec<(usize, usize)> = Vec::new();
        for &(index, package, file, ast) in &declaring {
            let lowered = lower_declarations(
                file,
                ast,
                &self.packages[package].name,
                &scope,
                &prep,
                &mut self.buckets[index],
            );
            counts.push((lowered.classes.len(), lowered.actors.len()));
            packages.push((index, lowered.package));
            classes.extend(lowered.classes);
            actors.extend(lowered.actors);
            pending.extend(lowered.pending);
        }
        drop(prep);

        let mut tagged = self.check_classes(&classes);

        // Inline actors blocks from every file join one union policy set:
        // cycle detection runs per block first; separation of duty,
        // self-narrowing, and delegations span the union (same-named actors
        // pool their permits across files).
        let cyclic = detect_actor_cycles(&actors, &mut tagged);
        if !cyclic {
            validate_actor_never_both_union(&actors, &mut tagged);
            validate_actor_self_narrowing_union(&actors, &mut tagged);
            validate_actor_delegations_union(&actors, &mut tagged);
            validate_actor_obligations(&actors, &mut tagged);
        }
        resolve_via_memberships(&actors, pending.iter_mut());

        // Cross-file blocks with the same name stay separate blocks: the
        // union semantics pool same-named actors at validation, and each
        // package carries what it declares.
        let mut model = ir::Model::new();
        let mut classes = classes.into_iter();
        let mut actors = actors.into_iter();
        for ((index, package), (class_count, actor_count)) in packages.into_iter().zip(counts) {
            let lowered = LoweredFile {
                package,
                classes: classes.by_ref().take(class_count).collect(),
                actors: actors.by_ref().take(actor_count).collect(),
                pending: Vec::new(),
            };
            model.packages.push(lowered.join(
                &self.schemas[index],
                std::mem::take(&mut vocabularies[index]),
            ));
        }
        model.packages.extend(rune_packages);
        tagged.extend(check_model_conditions(&mut model, &pending));
        LoweredUnion { model, tagged }
    }

    /// The class-graph passes over the assembled class universe.
    fn check_classes(&self, classes: &[ClassRecord]) -> Vec<(String, Diagnostic)> {
        let mut tagged: Vec<(String, Diagnostic)> = Vec::new();
        detect_inheritance_cycles(classes, &mut tagged);
        validate_opposites(classes, &mut tagged);
        // Stripped-name uniqueness (issue pherolang#177), per package: only
        // the error-free files' declarations participate (a file with errors
        // is dropped downstream, so it can neither collide nor anchor
        // containment).
        let healthy: HashSet<&str> = self
            .files
            .iter()
            .zip(&self.buckets)
            .filter(|(_, bucket)| !bucket.iter().any(Diagnostic::is_error))
            .map(|(file, _)| file.path)
            .collect();
        let kept_classes = classes
            .iter()
            .filter(|class| healthy.contains(class.file.as_str()));
        let enum_entries = self
            .declaring()
            .filter(|(_, _, file, _)| healthy.contains(file.path))
            .flat_map(|(index, package, file, _)| {
                self.enums[index]
                    .iter()
                    .map(move |decl| (self.packages[package].name.as_str(), file.path, *decl))
            });
        tagged.extend(names::check_name_uniqueness(&names::name_records(
            kept_classes,
            enum_entries,
        )));
        tagged
    }
}

/// Compiles several `.mox` files — one package per file — into one
/// multi-package model.
///
/// Every file lowers against the union namespace of all packages
/// ([`Scope::Domains`]), so declarations may reference types across
/// packages (`refers`, `extends`, attribute types; a bare name must be
/// unique across packages, a qualified `<package>.<Name>` must match one).
/// Cross-file rules run over the assembled universe: inheritance cycles are
/// detected across packages, while `contains`/`container` targets and
/// opposites are restricted to the declaring package. Inline `actors` blocks
/// from every file join one union policy set. Returns the model (or `None`
/// when any error exists) plus diagnostics tagged with their file's path,
/// each file's diagnostics contiguous and in input order.
pub(crate) fn compile_multi(
    files: &[MultiFile<'_>],
    imports: &crate::DomainImports,
) -> MultiOutcome {
    let mut union = Union::index(files, imports);
    let mut rune = union.import_rune(imports);
    let LoweredUnion { model, tagged } = union.lower(imports, std::mem::take(&mut rune.packages));

    let mut diags: Vec<(String, Diagnostic)> = Vec::new();
    for (file, bucket) in files.iter().zip(union.buckets) {
        diags.extend(bucket.into_iter().map(|d| (file.path.to_string(), d)));
    }
    diags.extend(tagged);
    let rune_diagnostics = rune.tagged_diagnostics();
    let blocked = diags
        .iter()
        .chain(&rune_diagnostics)
        .any(|(_, diagnostic)| diagnostic.is_error());
    ((!blocked).then_some(model), diags, rune_diagnostics)
}

/// The per-file outcome of [`compile_union_per_file`].
pub(crate) struct PerFileCompilation {
    /// The file's own package — plus, on the first file declaring an
    /// `import rune`, the outcome's synthetic packages — or `None` when
    /// any error-severity diagnostic was produced for this file or one of
    /// its Rune dependencies failed.
    pub model: Option<ir::Model>,
    /// All diagnostics for this file, untagged (the caller knows the file).
    pub diagnostics: Vec<Diagnostic>,
    /// Rune content diagnostics, each tagged with its rosetta key path
    /// (rendered against the retained rosetta texts, not the domain's).
    /// Collected on the first rune-importing file.
    pub rune_diagnostics: Vec<(String, Diagnostic)>,
}

/// Compiles several `.mox` domain files against one shared union namespace,
/// keeping the results per file: every file lowers against the union of all
/// packages (so declarations may reference types across files), but a file
/// with errors yields `(None, its diagnostics)` while the remaining files
/// still compile successfully. This is the shape the `.actor` import path
/// needs — an imported domain that fails to compile must not stop the other
/// imports from resolving for capability bindings and `when` conditions
/// (see [`compile_actor_file`], which re-lowers every error-free file's
/// inline actors blocks against the same union and re-checks conditions
/// against the combined context; identical diagnostics are deduplicated
/// there).
///
/// Unlike [`compile_multi`] there is deliberately no all-or-nothing model:
/// callers assemble what they need from the per-file results.
///
/// `import schema` declarations resolve through `imports.schemas`; `import
/// rune` declarations resolve through `imports.rune`. A declaration
/// without a provider entry errors on the declaring file (which blocks its
/// model). Rune blocking is per namespace: a namespace whose rosetta
/// content produced errors drops its synthetic package, and a file loses
/// its model only when one of its own imports failed outright (the rosetta
/// file failed to parse) or targets a failed namespace — a file whose
/// imports all succeeded keeps its model even when other namespaces failed.
/// Content diagnostics are keyed by rosetta path: they collect in
/// [`PerFileCompilation::rune_diagnostics`] on the first rune-importing
/// file, whose model carries the synthetic packages (the same first-declared
/// ownership the package declarations follow).
pub(crate) fn compile_union_per_file(
    files: &[MultiFile<'_>],
    imports: &crate::DomainImports,
) -> Vec<PerFileCompilation> {
    let mut union = Union::index(files, imports);
    let mut rune = union.import_rune(imports);

    // Import-level Rune diagnostics route to their declaring file's bucket
    // (where the severity blocks that file's model); content diagnostics
    // stay rosetta-keyed.
    let mut rune_diagnostics: Vec<(String, Diagnostic)> = Vec::new();
    for (origin, diagnostic) in std::mem::take(&mut rune.diagnostics) {
        match origin {
            DiagnosticOrigin::DeclaringFile { path } => {
                // The declaring path is always one of the compilation's
                // files; the fallback keeps the diagnostic visible if a
                // future origin ever is not.
                match files.iter().position(|file| file.path == path) {
                    Some(index) => union.buckets[index].push(diagnostic),
                    None => rune_diagnostics.push((path, diagnostic)),
                }
            }
            DiagnosticOrigin::Content { path } => rune_diagnostics.push((path, diagnostic)),
        }
    }

    let rune_packages = rune.packages.clone();
    let LoweredUnion { model, tagged } = union.lower(imports, rune_packages);

    // The cross-file passes tag diagnostics with the declaring file, so each
    // lands in that file's bucket: a cycle or invalid opposite blocks only
    // its own file's model, and the error-free files keep resolving for the
    // actor path. `compile_actor_file` re-derives the actor passes for
    // error-free files and deduplicates identical diagnostics, so files
    // whose classes failed still get their actor-block diagnostics here.
    let file_by_path: HashMap<&str, usize> = files
        .iter()
        .enumerate()
        .map(|(index, file)| (file.path, index))
        .collect();
    for (file, diagnostic) in tagged {
        let index = file_by_path.get(file.as_str()).copied().unwrap_or(0);
        union.buckets[index].push(diagnostic);
    }

    // One single-package model per file, dropped when that file produced any
    // error or its own Rune dependencies failed (an import whose rosetta
    // file failed to parse, or whose namespace failed). The first
    // rune-importing file additionally carries the synthetic packages.
    let rune_owner = rune
        .owner
        .as_ref()
        .and_then(|owner| files.iter().position(|file| file.path == *owner));
    files
        .iter()
        .zip(std::mem::take(&mut union.buckets))
        .enumerate()
        .map(|(index, (file, diagnostics))| {
            let owns_rune = Some(index) == rune_owner;
            let blocked = diagnostics.iter().any(Diagnostic::is_error) || rune.blocks(file.path);
            let model = (!blocked).then(|| {
                let package = union.file_package[index].expect("lowered files declare a package");
                let mut own = ir::Model::new();
                own.packages.push(model.packages[package].clone());
                if owns_rune {
                    own.packages.extend(rune.packages.iter().cloned());
                }
                own
            });
            PerFileCompilation {
                model,
                diagnostics,
                rune_diagnostics: if owns_rune {
                    std::mem::take(&mut rune_diagnostics)
                } else {
                    Vec::new()
                },
            }
        })
        .collect()
}

/// Resolves and validates a parsed model and lowers it into the Core IR.
///
/// Returns the IR (with `Model::phero_version` and `formatVersion` set) plus
/// the model's diagnostics and the tagged diagnostics of its `import rune`
/// declarations, or a `None` model when any error-severity diagnostic was
/// produced. `path` locates the model on disk: vocabulary snapshots are read
/// from a `vocab/` directory next to the source, and pins from `model.lock`
/// next to that.
pub(crate) fn compile(
    path: &str,
    source: &str,
    model: &mox::Model,
    imports: &crate::DomainImports,
) -> (
    Option<ir::Model>,
    Vec<Diagnostic>,
    Vec<(String, Diagnostic)>,
) {
    let mut diags = Vec::new();

    let Some(package_decl) = &model.package else {
        diags.push(missing_package());
        return (None, diags, Vec::new());
    };
    let package = package_decl.name.full_name();
    let declared = index_declarations(path, model, imports, &mut diags);

    // Lower the file's `import rune` declarations into synthetic packages
    // (one per rosetta namespace, after the declared package). Their
    // namespaces join the resolution scope, so the file's own declarations
    // can reference the imported types bare or qualified.
    let mut rune = crate::rune::compile_rune_imports(
        &[(path, model)],
        &[(package.as_str(), path)],
        &imports.rune,
    );

    // Vocabularies lower first: their entry keys are needed while
    // validating class attribute defaults below.
    let vocabularies = lower_file_vocabularies(path, model, imports, &mut diags);
    let mut prep = PrepMaps::empty();
    prep.add_file(&package, model, &declared.enums, &vocabularies);

    // With Rune namespaces present the scope becomes the multi-package
    // union (the declaring package first), which is what makes `refers
    // oracle.basic.Trade` resolve.
    let mut domains: Vec<DomainPackage> = Vec::new();
    let scope = if rune.namespaces.is_empty() {
        Scope::Single {
            package: &package,
            kinds: &declared.kinds,
        }
    } else {
        domains.push(DomainPackage {
            name: package.clone(),
            kinds: declared.kinds.clone(),
        });
        domains.append(&mut rune.namespaces);
        Scope::Domains { packages: &domains }
    };
    let file = MultiFile {
        path,
        source,
        ast: Some(model),
        parse_diagnostics: &[],
    };
    let mut lowered = lower_declarations(&file, model, &package, &scope, &prep, &mut diags);
    drop(prep);

    // The class-graph passes produce tagged diagnostics (the multi-file path
    // needs the file); here every tag is this same file, so they are
    // stripped to keep the single-file diagnostic shape unchanged.
    let mut class_diags: Vec<(String, Diagnostic)> = Vec::new();
    detect_inheritance_cycles(&lowered.classes, &mut class_diags);
    validate_opposites(&lowered.classes, &mut class_diags);
    diags.extend(class_diags.into_iter().map(|(_, diagnostic)| diagnostic));

    // Stripped-name uniqueness (issue pherolang#177), per package over classes
    // and enums. The no-verdict discipline: a model that already failed to
    // lower adds no cascading noise — the check runs only when every
    // diagnostic so far is clean, because a broken model can hide
    // containment and produce wrong verdicts.
    if !diags.iter().any(Diagnostic::is_error) {
        let enum_entries = declared
            .enums
            .iter()
            .map(|decl| (package.as_str(), path, *decl));
        let records = names::name_records(&lowered.classes, enum_entries);
        diags.extend(
            names::check_name_uniqueness(&records)
                .into_iter()
                .map(|(_, diagnostic)| diagnostic),
        );
    }

    // Actors validation: name-resolution errors were emitted during
    // lowering; cycle detection runs before the ancestor walks, which are
    // skipped entirely for cyclic blocks (their results would be
    // meaningless).
    let mut tagged = Vec::new();
    let cyclic = detect_actor_cycles(&lowered.actors, &mut tagged);
    if !cyclic {
        validate_actor_never_both(&lowered.actors, &mut tagged);
        validate_actor_self_narrowing(&lowered.actors, &mut tagged);
        validate_actor_delegations(&lowered.actors, &mut tagged);
        validate_actor_obligations(&lowered.actors, &mut tagged);
    }

    let pending = std::mem::take(&mut lowered.pending);
    let mut model = ir::Model::new();
    model
        .packages
        .push(lowered.join(&declared.schemas, vocabularies));
    // The synthetic Rune packages follow every declared `.mox` package.
    model.packages.append(&mut rune.packages);
    tagged.extend(check_model_conditions(&mut model, &pending));
    diags.extend(tagged.into_iter().map(|(_, diagnostic)| diagnostic));

    let rune_diagnostics = rune.tagged_diagnostics();
    let blocked = diags.iter().any(Diagnostic::is_error)
        || rune_diagnostics
            .iter()
            .any(|(_, diagnostic)| diagnostic.is_error());
    ((!blocked).then_some(model), diags, rune_diagnostics)
}

/// Compiles an `.actor` file against its imported domain models:
///
/// 1. every import must name a provided domain (duplicates are fine — the
///    domain joins the union once);
/// 2. the union policy set is the actor file's blocks (source order)
///    followed by each domain's inline blocks (imports in first-appearance
///    order), each block keeping its own name (duplicate block names error
///    on the later occurrence);
/// 3. capability `on X` resolves against the combined namespace of all
///    domains;
/// 4. cycles, separation of duty, and self-narrowing are validated over the
///    union, and every `when` condition is type-checked against the resolved
///    capability class;
/// 5. capability coverage (pherolang#128's J4 at compile time): with
///    `designs` provided, every capability a grant or delegation hands out
///    must be carried by an operation or search of some design, else the
///    grant entry's diagnostic names the dangling capability spanned on its
///    reference (`grantedCapabilityUncarried`); an empty slice is silent;
/// 6. capability-noun classification (pherolang#144): with `designs`
///    provided — and every domain lowered, the rule-6 discipline — each
///    capability's resolved class joins the aggregate machinery, and a
///    class some design marks a contained, repository-holding entity
///    warns on the capability's class span toward its aggregate root;
///    value and root verdicts are clean, and no verdict (no design, a dto,
///    a repository-less entity) stays silent;
/// 7. any error (in any file) blocks the artifact.
///
/// Returns the actor model (or `None`) plus diagnostics from every file,
/// each tagged with its path. Duplicate diagnostics (a domain already
/// reported an issue on its own that the union passes re-find) are removed.
pub(crate) fn compile_actor_file(
    actor_path: &str,
    actor_source: &str,
    actor_ast: Option<&mox::ActorFile>,
    actor_diagnostics: &[Diagnostic],
    domains: &[DomainUnit],
    designs: &[ir::ddd::DddModel],
) -> (Option<ir::ActorModel>, Vec<(String, Diagnostic)>) {
    // Import resolution: each import must name one of the provided domains.
    let imports = actor_ast
        .map(|ast| ast.imports.as_slice())
        .unwrap_or_default();
    let mut import_diagnostics = Vec::new();
    for import in imports {
        if !domains.iter().any(|unit| unit.path == import.path) {
            import_diagnostics.push(
                Diagnostic::error(
                    format!("imported file \"{}\" was not provided", import.path),
                    Some(import.span),
                )
                .numbered(E_IMPORTED_FILE_NOT_PROVIDED),
            );
        }
    }

    let mut diags =
        pipeline::engine_diags(actor_path, actor_diagnostics, import_diagnostics, domains);

    // The combined namespace of the usable domains (imported and
    // error-free), in first-appearance order. A domain that lowered
    // successfully had its `import schema` declarations validated, so they
    // contribute their nominal class names here.
    let packages = domain_namespaces(domains);
    let scope = Scope::Domains {
        packages: &packages,
    };

    // The aggregate classification of capability nouns (pherolang#144): only
    // when designs are provided and every domain lowered — the rule-6
    // discipline (a domain that failed to lower may hide containment, and
    // a wrong verdict is worse than none; its diagnostics already block
    // the artifact). An empty design slice is the exact plain behavior.
    let classification = if designs.is_empty() {
        None
    } else {
        crate::ddd::union_model(domains).map(|union| NounClassification::classify(designs, &union))
    };

    // Lower the union policy set: actor-file blocks first, then each
    // domain's inline blocks.
    let mut records: Vec<ActorsRecord> = Vec::new();
    let mut pending: Vec<PendingCondition> = Vec::new();
    let mut block_names: Vec<(String, Span, String)> = Vec::new();
    {
        let mut lower_block = |decl: &mox::ActorsDecl, source: &str, file: &str| {
            let mut local = Vec::new();
            let (record, conditions) = lower_actors(
                decl,
                source,
                file,
                &scope,
                classification.as_ref(),
                &mut local,
            );
            diags.extend(local.into_iter().map(|d| (file.to_string(), d)));
            records.push(record);
            pending.extend(conditions);
            block_names.push((decl.name.text.clone(), decl.name.span, file.to_string()));
        };
        if let Some(ast) = actor_ast {
            for decl in &ast.blocks {
                lower_block(decl, actor_source, actor_path);
            }
        }
        for unit in domains {
            if unit.model.is_none() {
                continue;
            }
            if let Some(ast) = &unit.ast {
                for decl in &ast.declarations {
                    if let mox::Decl::Actors(decl) = decl {
                        lower_block(decl, &unit.source, &unit.path);
                    }
                }
            }
        }
    }

    // Duplicate block names across the union: the later occurrence errors.
    for (index, (name, span, file)) in block_names.iter().enumerate() {
        if block_names[..index].iter().any(|(seen, _, _)| seen == name) {
            diags.push((
                file.clone(),
                Diagnostic::error(format!("duplicate actors block `{name}`"), Some(*span))
                    .numbered(E_DUPLICATE_ACTOR_NAME),
            ));
        }
    }

    // Set-level validation over the union.
    let cyclic = detect_actor_cycles(&records, &mut diags);
    if !cyclic {
        validate_actor_never_both_union(&records, &mut diags);
        validate_actor_self_narrowing_union(&records, &mut diags);
        validate_actor_delegations_union(&records, &mut diags);
        validate_actor_obligations(&records, &mut diags);
    }
    resolve_via_memberships(&records, pending.iter_mut());
    // Capability coverage (pherolang#128): independent of acyclicity, it
    // resolves names, not lineages.
    validate_capability_coverage(&records, designs, &mut diags);

    // Condition typing over the combined class universe.
    let mut context_model = ir::Model::new();
    for unit in domains {
        if let Some(model) = &unit.model {
            context_model
                .packages
                .extend(model.packages.iter().cloned());
        }
    }
    let context = TypeContext::from_model(&context_model);
    diags.extend(check_pending_conditions(&pending, &context));
    for record in &mut records {
        fill_delegation_tenants(&mut record.def, &context);
    }

    // Drop diagnostics the domains already reported on their own and the
    // union passes re-found (identical file, severity, message, span).
    let mut unique: Vec<(String, Diagnostic)> = Vec::new();
    for entry in diags {
        if !unique.contains(&entry) {
            unique.push(entry);
        }
    }
    let diags = unique;

    let blocked = diags.iter().any(|(_, diagnostic)| diagnostic.is_error());
    let model = (!blocked).then(|| {
        let mut actor_model = ir::ActorModel::new();
        for record in records {
            actor_model = actor_model.block(record.def);
        }
        actor_model
    });
    (model, diags)
}
