//! The mapping (the module contract's rules 1–9): resolved Rune elements →
//! phero-ir definitions in synthetic packages, and Rune functions →
//! signature-only operations. Function body targets are [`super::bodies`].

use std::collections::{BTreeSet, HashMap, HashSet};

use phero_diagnostics::domain::{E_RUNE_FUNCTION_PARTIAL, E_RUNE_NAMESPACE_COLLISION};
use phero_ir as ir;
use phero_rune_model::{CardinalityMax, ModelFile, SemanticElement};
use phero_rune_resolve::{ElementId, Resolution};
use phero_syntax::Span;

use super::diagnostics::DiagnosticOrigin;
use super::BUILTIN_NAMESPACE;
use crate::diagnostic::Diagnostic;
use crate::lower::TopKind;

/// One lowered sigil element: what a resolved reference to it means in the
/// pherolang world.
#[derive(Debug, Clone)]
pub(super) enum Target {
    /// Maps to a pherolang primitive (the `boolean`, `string`, `int`,
    /// `number`, and `date` builtins).
    Primitive(ir::PrimitiveType),
    /// A named definition in a synthetic package.
    Def {
        package: String,
        name: String,
        kind: TargetKind,
    },
}

/// The pherolang kind of a named synthetic definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetKind {
    Class,
    Interface,
    Enum,
    Datatype,
}

impl Target {
    /// The resolved IR type reference for this target.
    pub(super) fn to_ir(&self) -> ir::TypeRef {
        match self {
            Target::Primitive(primitive) => ir::TypeRef::Primitive(*primitive),
            Target::Def {
                package,
                name,
                kind,
            } => match kind {
                TargetKind::Class => ir::TypeRef::Class {
                    package: package.clone(),
                    name: name.clone(),
                },
                TargetKind::Interface => ir::TypeRef::Interface {
                    package: package.clone(),
                    name: name.clone(),
                },
                TargetKind::Enum => ir::TypeRef::Enum {
                    package: package.clone(),
                    name: name.clone(),
                },
                TargetKind::Datatype => ir::TypeRef::Datatype {
                    package: package.clone(),
                    name: name.clone(),
                },
            },
        }
    }
}

/// The pherolang primitive mapped to a builtin `com.rosetta.model` element
/// name, when one exists (the module contract's mapping table, rule 6).
pub(super) fn builtin_primitive(name: &str) -> Option<ir::PrimitiveType> {
    match name {
        "boolean" => Some(ir::PrimitiveType::Boolean),
        "string" => Some(ir::PrimitiveType::String),
        "int" => Some(ir::PrimitiveType::Int),
        "number" => Some(ir::PrimitiveType::Double),
        "date" => Some(ir::PrimitiveType::Date),
        _ => None,
    }
}

/// The lowered definitions of one synthetic namespace.
#[derive(Default)]
pub(super) struct NamespaceContent {
    pub(super) enums: Vec<ir::EnumDef>,
    pub(super) datatypes: Vec<ir::DatatypeDef>,
    pub(super) interfaces: Vec<ir::InterfaceDef>,
    pub(super) classes: Vec<ir::ClassDef>,
    pub(super) functions: Vec<ir::Operation>,
}

/// A builtin definition emitted into `com.rosetta.model` when referenced.
pub(super) enum BuiltinDef {
    Datatype(ir::DatatypeDef),
    Enum(ir::EnumDef),
}

/// Lowers the resolved sigil model into synthetic pherolang packages.
pub(super) struct Lowerer<'a> {
    pub(super) resolution: &'a Resolution,
    /// The rosetta source text per selected file (keyed by the file's name,
    /// which is the candidate key) — verbatim function bodies slice it.
    pub(super) texts: HashMap<&'a str, &'a str>,
    /// What each resolved element id means in pherolang terms.
    pub(super) targets: HashMap<usize, Target>,
    /// User namespaces in first-appearance order.
    pub(super) order: Vec<String>,
    /// The lowered content per namespace.
    pub(super) packages: HashMap<String, NamespaceContent>,
    /// The referencable kinds per namespace, for `.mox`-side resolution.
    pub(super) namespace_kinds: HashMap<String, HashMap<String, TopKind>>,
    /// Builtin definitions by element name (emitted only when referenced).
    pub(super) builtins: Vec<(String, BuiltinDef)>,
    /// Warnings raised while lowering (currently: functions without an
    /// output), keyed by the rosetta file's name for diagnostic routing.
    pub(super) warnings: Vec<(String, Diagnostic)>,
}

impl<'a> Lowerer<'a> {
    pub(super) fn new(resolution: &'a Resolution, texts: HashMap<&'a str, &'a str>) -> Self {
        Self {
            resolution,
            texts,
            targets: HashMap::new(),
            order: Vec::new(),
            packages: HashMap::new(),
            namespace_kinds: HashMap::new(),
            builtins: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Registers what every builtin element means: mapped primitives and
    /// opaque datatypes/enums in `com.rosetta.model` (skipped kinds register
    /// nothing — references to them are sigil `E0106` errors).
    pub(super) fn register_builtins(&mut self) {
        // The builtin prefix is always exactly two files (the sigil
        // embedding contract); their elements occupy the first flat ids.
        let builtin_count: usize = self.resolution.files[..2]
            .iter()
            .map(|file| file.elements.len())
            .sum();
        for id in 0..builtin_count {
            let element = self.resolution.element(ElementId(id));
            let name = element.name().to_string();
            let target = match element {
                SemanticElement::BasicType(_) => match builtin_primitive(&name) {
                    Some(primitive) => Target::Primitive(primitive),
                    None => self.builtin_datatype(&name, element),
                },
                SemanticElement::RecordType(_) => match builtin_primitive(&name) {
                    // The builtin `date` record type is pherolang's date
                    // primitive; the date/time family stays opaque.
                    Some(primitive) => Target::Primitive(primitive),
                    None => self.builtin_datatype(&name, element),
                },
                SemanticElement::TypeAlias(_) => match builtin_primitive(&name) {
                    // The builtin `int` alias is pherolang's int primitive;
                    // other aliases lower as datatypes (e.g. `calculation`
                    // keeps wrapping `string`).
                    Some(primitive) => Target::Primitive(primitive),
                    None => self.builtin_datatype(&name, element),
                },
                SemanticElement::Enumeration(_) => {
                    let mut enum_def = ir::EnumDef::new(name.clone(), lower_enum_values(element));
                    enum_def.description = element_definition(element);
                    self.builtins
                        .push((name.clone(), BuiltinDef::Enum(enum_def)));
                    Target::Def {
                        package: BUILTIN_NAMESPACE.to_string(),
                        name,
                        kind: TargetKind::Enum,
                    }
                }
                // Skipped builtin kinds: builtin library functions and
                // annotations declare nothing referencable (user functions
                // lower per rule 8, but as operations, never as types).
                _ => continue,
            };
            self.targets.insert(id, target);
        }
    }

    /// The opaque datatype a non-primitive builtin basic type/record
    /// type/type alias lowers into, carrying its declaration's definition.
    pub(super) fn builtin_datatype(&mut self, name: &str, element: &SemanticElement) -> Target {
        let mut datatype = ir::DatatypeDef::new(name, None);
        datatype.description = element_definition(element);
        // A type alias wrapping a primitive keeps the wrap (`calculation`
        // wraps `string`); basic and record types are fully opaque.
        if let SemanticElement::TypeAlias(alias) = element {
            if let Some(id) = alias.type_ref.resolved {
                if let Some(Target::Primitive(primitive)) = self.targets.get(&id) {
                    datatype.platform = Some(primitive.to_string());
                }
            }
        }
        self.builtins
            .push((name.to_string(), BuiltinDef::Datatype(datatype)));
        Target::Def {
            package: BUILTIN_NAMESPACE.to_string(),
            name: name.to_string(),
            kind: TargetKind::Datatype,
        }
    }

    /// Orders the user namespaces by first appearance and registers every
    /// referencable element's target (references may point forward).
    pub(super) fn collect_namespaces(&mut self, files: &[&ModelFile]) {
        for file in files {
            if !self.order.contains(&file.namespace) {
                self.order.push(file.namespace.clone());
                self.packages.entry(file.namespace.clone()).or_default();
            }
            // (name, kind, flat id) per referencable element, collected
            // first so the kind table is not borrowed across id lookups.
            let entries: Vec<(String, TargetKind, usize)> = file
                .elements
                .iter()
                .filter_map(|element| {
                    let kind = match element {
                        SemanticElement::Data(data) if data.is_choice => TargetKind::Interface,
                        SemanticElement::Data(_) => TargetKind::Class,
                        SemanticElement::Enumeration(_) => TargetKind::Enum,
                        SemanticElement::TypeAlias(_) | SemanticElement::RecordType(_) => {
                            TargetKind::Datatype
                        }
                        // BasicTypes only exist in the builtin namespace; all
                        // other kinds are skipped in v1 and register nothing.
                        _ => return None,
                    };
                    Some((
                        element.name().to_string(),
                        kind,
                        self.flat_id(file, element.name()),
                    ))
                })
                .collect();
            let kinds = self
                .namespace_kinds
                .entry(file.namespace.clone())
                .or_default();
            for (name, kind, id) in entries {
                kinds.insert(
                    name.clone(),
                    match kind {
                        TargetKind::Interface => TopKind::Interface,
                        TargetKind::Class => TopKind::Class,
                        TargetKind::Enum => TopKind::Enum,
                        TargetKind::Datatype => TopKind::Datatype,
                    },
                );
                self.targets.insert(
                    id,
                    Target::Def {
                        package: file.namespace.clone(),
                        name,
                        kind,
                    },
                );
            }
        }
    }

    /// The flat element id of a named element of `file` (ids are assigned in
    /// file submission order, then declaration order).
    pub(super) fn flat_id(&self, file: &ModelFile, name: &str) -> usize {
        let mut offset = 0;
        for candidate in &self.resolution.files {
            if candidate.name == file.name {
                for (index, element) in candidate.elements.iter().enumerate() {
                    if element.name() == name {
                        return offset + index;
                    }
                }
            }
            offset += candidate.elements.len();
        }
        unreachable!("element {name} of {} is registered", file.name)
    }

    /// Lowers every selected element into its namespace's content. Types
    /// lower before functions: a function's statement body is type-checked
    /// against the fully lowered namespace context, so the types it names
    /// must already be in place regardless of declaration order.
    pub(super) fn lower_elements(&mut self, files: &[&ModelFile]) {
        for functions_only in [false, true] {
            for file in files {
                let namespace = file.namespace.clone();
                for element in &file.elements {
                    let is_function = matches!(
                        element,
                        SemanticElement::Function(_) | SemanticElement::LibraryFunction(_)
                    );
                    if is_function != functions_only {
                        continue;
                    }
                    match element {
                        SemanticElement::Data(data) if data.is_choice => {
                            // A choice → interface; options and super types
                            // are skipped (rule 3).
                            let interface = interface_def(data);
                            self.packages
                                .get_mut(&namespace)
                                .expect("registered")
                                .interfaces
                                .push(interface);
                        }
                        SemanticElement::Data(data) => {
                            let class = self.lower_class(data, &namespace);
                            self.packages
                                .get_mut(&namespace)
                                .expect("registered")
                                .classes
                                .push(class);
                        }
                        SemanticElement::Enumeration(enumeration) => {
                            let mut enum_def = ir::EnumDef::new(
                                enumeration.name.clone(),
                                lower_enum_values(element),
                            );
                            enum_def.description = enumeration.definition.clone();
                            self.packages
                                .get_mut(&namespace)
                                .expect("registered")
                                .enums
                                .push(enum_def);
                        }
                        SemanticElement::TypeAlias(alias) => {
                            let datatype = self.lower_type_alias(alias);
                            self.packages
                                .get_mut(&namespace)
                                .expect("registered")
                                .datatypes
                                .push(datatype);
                        }
                        SemanticElement::Function(function) => {
                            if let Some(operation) = self.lower_function(file, function, &namespace)
                            {
                                self.packages
                                    .get_mut(&namespace)
                                    .expect("registered")
                                    .functions
                                    .push(operation);
                            }
                        }
                        SemanticElement::LibraryFunction(function) => {
                            if let Some(operation) =
                                self.lower_library_function(file, function, &namespace)
                            {
                                self.packages
                                    .get_mut(&namespace)
                                    .expect("registered")
                                    .functions
                                    .push(operation);
                            }
                        }
                        SemanticElement::BasicType(_) | SemanticElement::RecordType(_)
                            if namespace != BUILTIN_NAMESPACE =>
                        {
                            // User-level basic/record types lower to opaque
                            // datatypes so references resolve.
                            let mut datatype = ir::DatatypeDef::new(element.name(), None);
                            datatype.description = element_definition(element);
                            self.packages
                                .get_mut(&namespace)
                                .expect("registered")
                                .datatypes
                                .push(datatype);
                        }
                        // Everything else (builtin elements, skipped kinds)
                        // is handled by the builtin registration or
                        // deliberately skipped (rule 7).
                        _ => {}
                    }
                }
            }
        }
    }

    /// Maps one resolved sigil type reference to the pherolang equivalent.
    /// Unresolved references are already sigil errors; the placeholder type
    /// is discarded with the model.
    pub(super) fn map_type_ref(
        &self,
        namespace: &str,
        type_ref: &phero_rune_model::TypeRef,
    ) -> ir::TypeRef {
        type_ref
            .resolved
            .map(ElementId)
            .and_then(|id| self.targets.get(&id.0).cloned())
            .map(|target| target.to_ir())
            .unwrap_or_else(|| placeholder(namespace, type_ref))
    }

    /// A non-choice `Data` → `ClassDef`: attributes become attribute
    /// features, the resolved super type becomes extends (a choice parent
    /// becomes an interface reference, which pherolang classes may extend).
    pub(super) fn lower_class(
        &self,
        data: &phero_rune_model::Data,
        namespace: &str,
    ) -> ir::ClassDef {
        let extends = data
            .super_type
            .as_ref()
            .map(|super_type| vec![self.map_type_ref(namespace, super_type)])
            .unwrap_or_default();
        let features = data
            .attributes
            .iter()
            .map(|attribute| {
                let mut feature = ir::Feature::new(
                    attribute.name.clone(),
                    ir::FeatureKind::Attribute,
                    self.map_type_ref(namespace, &attribute.type_ref),
                    lower_cardinality(&attribute.cardinality),
                );
                feature.description = attribute.definition.clone();
                feature
            })
            .collect();
        let mut class = ir::ClassDef::new(data.name.clone(), extends, features);
        class.description = data.definition.clone();
        class
    }

    /// A `TypeAlias` → `DatatypeDef`, wrapping the target when it maps to a
    /// pherolang primitive and opaque otherwise (parameters are skipped).
    pub(super) fn lower_type_alias(&self, alias: &phero_rune_model::TypeAlias) -> ir::DatatypeDef {
        let platform = alias
            .type_ref
            .resolved
            .map(ElementId)
            .and_then(|id| self.targets.get(&id.0))
            .and_then(|target| match target {
                Target::Primitive(primitive) => Some(primitive.to_string()),
                Target::Def { .. } => None,
            });
        let mut datatype = ir::DatatypeDef::new(alias.name.clone(), platform);
        datatype.description = alias.definition.clone();
        datatype
    }

    /// A `Function` → signature-only [`ir::Operation`] (rule 8). Inputs map
    /// to parameters, the output to the return type, the definition to the
    /// description; the declaration's complete Rune source rides verbatim as
    /// the `"rosetta"` body target (dispatch, conditions, post-conditions,
    /// aliases, and set/add statements survive only inside that text). A
    /// statement-bearing function additionally lowers its statements into
    /// the checked `"rune"` body (rule 8's statement contract); a function
    /// whose statements cannot be translated or type-checked defers with a
    /// warning. A function without an output cannot become an operation —
    /// pherolang operations always return — and is skipped with a warning.
    pub(super) fn lower_function(
        &mut self,
        file: &ModelFile,
        function: &phero_rune_model::Function,
        namespace: &str,
    ) -> Option<ir::Operation> {
        let Some(output) = function.output.as_ref() else {
            self.warnings.push((
                file.name.clone(),
                Diagnostic::warning(
                    format!(
                        "function '{}' declares no output and is skipped: pherolang operations \
                         always return",
                        function.name
                    ),
                    Some(Span::from(function.span.start..function.span.end)),
                )
                .numbered(E_RUNE_FUNCTION_PARTIAL)
                .with_help("give the function an `output` block to lower its signature"),
            ));
            return None;
        };
        let params = function
            .inputs
            .iter()
            .map(|input| ir::OperationParam {
                name: input.name.clone(),
                type_: self.map_type_ref(namespace, &input.type_ref),
                multiplicity: optional_multiplicity(&input.cardinality),
            })
            .collect();
        let mut operation = ir::Operation::new(
            function.name.clone(),
            self.map_type_ref(namespace, &output.type_ref),
            params,
        );
        // The output's cardinality lowers into the return multiplicity (the
        // `0..1`/`0..*` return shapes); the required `(1..1)` stays unset.
        operation.return_multiplicity = optional_multiplicity(&output.cardinality);
        operation.description = function.definition.clone();
        self.with_rosetta_body(file, function.span, &mut operation);
        self.with_rune_body(file, function, &mut operation, output);
        Some(operation)
    }

    /// A `LibraryFunction` → signature-only [`ir::Operation`] (rule 8); an
    /// `is_array` parameter carries a `0..*` multiplicity. Library functions
    /// always declare a return type, so nothing is skipped; the Rune AST
    /// carries no return cardinality for them, so the operation's return
    /// multiplicity always stays unset.
    pub(super) fn lower_library_function(
        &mut self,
        file: &ModelFile,
        function: &phero_rune_model::LibraryFunction,
        namespace: &str,
    ) -> Option<ir::Operation> {
        let params = function
            .parameters
            .iter()
            .map(|parameter| ir::OperationParam {
                name: parameter.name.clone(),
                type_: self.map_type_ref(namespace, &parameter.type_ref),
                multiplicity: parameter.is_array.then_some(ir::Multiplicity {
                    lower: 0,
                    upper: ir::Upper::Unbounded,
                }),
            })
            .collect();
        let mut operation = ir::Operation::new(
            function.name.clone(),
            self.map_type_ref(namespace, &function.return_type),
            params,
        );
        operation.description = function.definition.clone();
        self.with_rosetta_body(file, function.span, &mut operation);
        Some(operation)
    }
}

impl<'a> Lowerer<'a> {
    /// Assembles the synthetic packages: user namespaces in first-appearance
    /// order, then `com.rosetta.model` with only the definitions lowered
    /// content actually references. Failed namespaces are skipped (their
    /// content is dropped), so the builtin emission only sees references
    /// from surviving content. Namespace/package collisions with the
    /// declared `.mox` packages error naming both sources. The lowerer is
    /// consumed exactly once here, so each namespace's `NamespaceContent`
    /// drains by value instead of cloning its collections.
    pub(super) fn finish(
        mut self,
        declared: &[(&str, &str)],
        anchor: &(String, Span),
        failed: &BTreeSet<String>,
        diagnostics: &mut Vec<(DiagnosticOrigin, Diagnostic)>,
    ) -> Vec<ir::Package> {
        let mut packages: Vec<ir::Package> = Vec::new();
        for namespace in &self.order {
            // Namespace/package collision: an error naming both sources —
            // the rosetta namespace and the `.mox` package of the same name.
            if let Some((_, mox_path)) = declared.iter().find(|(name, _)| name == namespace) {
                diagnostics.push((
                    DiagnosticOrigin::DeclaringFile {
                        path: anchor.0.clone(),
                    },
                    Diagnostic::error(
                        format!(
                            "imported rune namespace '{namespace}' collides with the package \
                             declared by '{mox_path}'"
                        ),
                        Some(anchor.1),
                    )
                    .numbered(E_RUNE_NAMESPACE_COLLISION)
                    .with_help(
                        "rename the `.mox` package or import a rosetta namespace with a \
                         distinct name",
                    ),
                ));
            }
            if namespace == BUILTIN_NAMESPACE || failed.contains(namespace) {
                continue;
            }
            // The lowerer is consumed here, so each namespace's content
            // moves out of the map by value — no per-collection clones.
            let content = self.packages.remove(namespace).expect("registered");
            let mut package = ir::Package::new(namespace.clone());
            package.enums = content.enums;
            package.datatypes = content.datatypes;
            package.interfaces = content.interfaces;
            package.classes = content.classes;
            package.functions = content.functions;
            packages.push(package);
        }
        // `com.rosetta.model` joins only when lowered content references it.
        let referenced = Self::referenced_builtins(&packages);
        if !referenced.is_empty() {
            if let Some((_, mox_path)) =
                declared.iter().find(|(name, _)| *name == BUILTIN_NAMESPACE)
            {
                diagnostics.push((
                    DiagnosticOrigin::DeclaringFile {
                        path: anchor.0.clone(),
                    },
                    Diagnostic::error(
                        format!(
                            "imported rune namespace '{BUILTIN_NAMESPACE}' collides with the \
                             package declared by '{mox_path}'"
                        ),
                        Some(anchor.1),
                    )
                    .numbered(E_RUNE_NAMESPACE_COLLISION)
                    .with_help(
                        "rename the `.mox` package or import a rosetta namespace with a \
                         distinct name",
                    ),
                ));
            }
            let mut package = ir::Package::new(BUILTIN_NAMESPACE);
            for (name, def) in &self.builtins {
                if !referenced.contains(name) {
                    continue;
                }
                match def {
                    BuiltinDef::Datatype(datatype) => package.datatypes.push(datatype.clone()),
                    BuiltinDef::Enum(enum_def) => package.enums.push(enum_def.clone()),
                }
            }
            packages.push(package);
        }
        packages
    }

    /// The builtin definition names referenced by `packages`. A fixed point
    /// is not needed: the emitted builtin definitions — opaque datatypes and
    /// a plain enum — reference nothing.
    pub(super) fn referenced_builtins(packages: &[ir::Package]) -> HashSet<String> {
        fn scan(type_ref: &ir::TypeRef, referenced: &mut HashSet<String>) {
            if let ir::TypeRef::Datatype { package, name }
            | ir::TypeRef::Enum { package, name }
            | ir::TypeRef::Class { package, name }
            | ir::TypeRef::Interface { package, name } = type_ref
            {
                if package == BUILTIN_NAMESPACE {
                    referenced.insert(name.clone());
                }
            }
        }
        let mut referenced = HashSet::new();
        for package in packages {
            for class in &package.classes {
                for type_ref in &class.extends {
                    scan(type_ref, &mut referenced);
                }
                for feature in &class.features {
                    scan(&feature.type_, &mut referenced);
                }
            }
            // Functions count too: a Rune function typed by a builtin
            // (e.g. a `zonedDateTime` input) must emit the referenced
            // definition, or the artifact carries a dangling type.
            for function in &package.functions {
                scan(&function.return_type, &mut referenced);
                for param in &function.params {
                    scan(&param.type_, &mut referenced);
                }
            }
        }
        referenced
    }
}

/// The interface a choice lowers into (options and super types are skipped:
/// a pherolang interface declares no features and has no extends).
pub(super) fn interface_def(data: &phero_rune_model::Data) -> ir::InterfaceDef {
    let mut interface = ir::InterfaceDef::new(data.name.clone());
    interface.description = data.definition.clone();
    interface
}

/// Sigil `Cardinality` → pherolang `Multiplicity`, verbatim. Sigil's parser
/// fills `(0..1)` for the implicit choice-option cardinality and requires
/// explicit cardinalities on regular attributes, so no default is applied
/// here.
pub(super) fn lower_cardinality(cardinality: &phero_rune_model::Cardinality) -> ir::Multiplicity {
    ir::Multiplicity {
        lower: cardinality.min,
        upper: match cardinality.max {
            CardinalityMax::Finite(max) => ir::Upper::Finite(max),
            CardinalityMax::Unbounded => ir::Upper::Unbounded,
        },
    }
}

/// A function input's cardinality as an [`ir::OperationParam`] multiplicity:
/// the required `(1..1)` stays unset (the domain-operation convention —
/// parameters are single-valued unless stated), anything else lowers
/// verbatim.
pub(super) fn optional_multiplicity(
    cardinality: &phero_rune_model::Cardinality,
) -> Option<ir::Multiplicity> {
    let multiplicity = lower_cardinality(cardinality);
    (multiplicity != ir::Multiplicity::REQUIRED).then_some(multiplicity)
}

/// An enumeration's literals in declaration order with synthesized values
/// `0..n-1` (pherolang enums require integer literal values); `display`
/// becomes the literal's `as` label, `definition` its description.
pub(super) fn lower_enum_values(element: &SemanticElement) -> Vec<ir::EnumLiteral> {
    let SemanticElement::Enumeration(enumeration) = element else {
        return Vec::new();
    };
    enumeration
        .values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let mut literal =
                ir::EnumLiteral::new(value.name.clone(), value.display.clone(), index as i64);
            literal.description = value.definition.clone();
            literal
        })
        .collect()
}

/// The definition text of the element kinds that lower to opaque datatypes.
pub(super) fn element_definition(element: &SemanticElement) -> Option<String> {
    match element {
        SemanticElement::BasicType(basic) => basic.definition.clone(),
        SemanticElement::RecordType(record) => record.definition.clone(),
        SemanticElement::TypeAlias(alias) => alias.definition.clone(),
        SemanticElement::Enumeration(enumeration) => enumeration.definition.clone(),
        _ => None,
    }
}

/// The placeholder type for references sigil could not resolve (the sigil
/// error blocks the artifact, so the exact value is never observed).
pub(super) fn placeholder(namespace: &str, type_ref: &phero_rune_model::TypeRef) -> ir::TypeRef {
    ir::TypeRef::Class {
        package: namespace.to_string(),
        name: type_ref
            .name
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_string(),
    }
}
