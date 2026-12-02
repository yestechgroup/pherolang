//! The Rune model artifact: a resolved `.rosetta` pool — its namespaces,
//! their elements (types, choices, enumerations, aliases, functions, rules,
//! reports, …), every reference already resolved to a qualified name, and
//! the resolution diagnostics — produced by the `.rosetta` surface
//! (`phero_driver::rune::compile_rune`, `pherolang ir`/`build`) and read by
//! the semantic graph, the editor, and downstream consumers (RN19,
//! pherolang#422).
//!
//! This is a standalone, versioned wire artifact in the [pherolang] family,
//! versioned independently of [`crate::FORMAT_VERSION`] via
//! [`RUNE_MODEL_FORMAT_VERSION`] — the [`crate::ActorModel`] precedent
//! (wire contract rule 10). It replaces the hand-rendered `sigil-model/1`
//! canonical JSON the toolchain carried as a documented carve-out until
//! RN19. The [wire format contract](crate#wire-format-contract) applies
//! unchanged:
//!
//! - **Casing.** Struct fields serialize as `camelCase` (`formatVersion`,
//!   `superType`, `rationaleAuthor`); enum tags as camelCase strings
//!   (`"typeAlias"`, `"symbolReference"`).
//! - **Tagged enums.** [`RuneElement`], [`RuneExpr`], [`ArgumentValue`],
//!   [`QualifierValue`], and [`SwitchGuard`] are *adjacently* tagged like
//!   [`crate::TypeRef`]: `{"type": "<variant>", "value": <payload>}`. Unit
//!   variants carry no `"value"` key (`{"type": "implicitVariable"}`).
//! - **Verbatim text.** Number and integer literals carry their source text
//!   (`"0.01"`, not a float), so the artifact holds no floating-point value
//!   and every type derives [`Eq`] (rule 14). Binary operators carry their
//!   Rune spelling (`"+"`, `"and"`, `"contains"`).
//! - **Resolved references.** A [`RuneTypeRef`] carries the written name
//!   plus `resolved`, the target's fully qualified name (absent when the
//!   reference did not resolve — a diagnostic says why). By-name references
//!   (report bodies, eligibility rules, transform targets) carry the
//!   resolved qualified name, falling back to the written name.
//! - **Builtins are referenced, not carried.** The built-in library
//!   (`com.rosetta.model`: `basictypes.rosetta`, `annotations.rosetta`) is
//!   fixed compiler content: `builtins` names the files a reference may
//!   resolve into, and `files` holds the user files only.
//! - **Version gate.** [`RuneModel::from_json`] rejects any other
//!   `formatVersion` (absent reports as 0) with
//!   [`crate::IrError::UnsupportedFormatVersion`] rather than guessing.
//! - **Empty = minimal.** Every collection field is `#[serde(default)]` and
//!   omitted when empty, optional fields are omitted when absent, and
//!   `false` flags are omitted — an empty artifact serializes as exactly
//!   `{"formatVersion":1}`.
//! - **Forward compatibility.** Unknown JSON fields are ignored on
//!   deserialize; every field added after v1 must follow the same
//!   default + skip discipline.
//!
//! # Semantics consumers can rely on
//!
//! The element vocabulary mirrors the Rune Ecore metamodel
//! (`com.regnosys.rosetta.rosetta`, `…rosetta.simple`) as the Java
//! 9.58.1 reference implementation defines it; `docs/RUNE.md` is the
//! concept matrix. Two derived behaviours are carried explicitly:
//!
//! - A [`RuneElement::Choice`] with no declared conditions carries the
//!   Ecore model's derived `Choice` one-of condition, as
//!   `Choice.getConditions()` reports it.
//! - A [`RuneElement::TypeAlias`]'s conditions see the alias parameters
//!   (RN20, pherolang#439).
//!
//! The artifact never carries source spans except on [`RuneDiagnostic`]s,
//! whose positions are 1-based lines and character (Unicode scalar)
//! columns.
//!
//! [pherolang]: https://github.com/yestechgroup/pherolang

use serde::{Deserialize, Serialize};

use crate::wire::is_false;

/// The artifact format version this crate writes and accepts for Rune
/// model artifacts ([`RuneModel`]).
///
/// Bump whenever the Rune model wire format changes incompatibly; this
/// marker is versioned independently of every other artifact marker — see
/// the [version-marker inventory](crate#version-markers).
pub const RUNE_MODEL_FORMAT_VERSION: u32 = 1;

/// The Rune model artifact root: one resolved `.rosetta` compile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneModel {
    /// Always [`RUNE_MODEL_FORMAT_VERSION`] when written by this crate.
    pub format_version: u32,
    /// The built-in library files references may resolve into (referenced,
    /// never carried).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builtins: Vec<BuiltinFile>,
    /// The user files, in compile order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<RuneFile>,
    /// Resolution diagnostics, in emission order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<RuneDiagnostic>,
}

impl RuneModel {
    /// An empty artifact stamped with [`RUNE_MODEL_FORMAT_VERSION`].
    pub fn new() -> Self {
        RuneModel {
            format_version: RUNE_MODEL_FORMAT_VERSION,
            builtins: Vec::new(),
            files: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
}

crate::wire::versioned_artifact!(
    RuneModel,
    RUNE_MODEL_FORMAT_VERSION,
    "the Rune model artifact"
);

/// A built-in library file, by reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinFile {
    /// The file name (`basictypes.rosetta`).
    pub name: String,
    /// The namespace it declares (`com.rosetta.model`).
    pub namespace: String,
    /// Its declared version, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// One user `.rosetta` file: a namespace and its elements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneFile {
    /// The file name as the host provided it.
    pub name: String,
    /// The declared namespace.
    pub namespace: String,
    /// `namespace … override`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub overridden: bool,
    /// The `scope` declaration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<RuneScope>,
    /// The declared version (the Ecore default is `"0.0.0"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The `import` declarations, in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<RuneImport>,
    /// The `qualifiedType` root configurations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configurations: Vec<Configuration>,
    /// The elements, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<RuneElement>,
}

impl RuneFile {
    /// An empty entry for `name` in `namespace`: what a host feeds the graph
    /// for a file the compile produced no entry for (an empty namespace
    /// emits only the file node).
    pub fn new(name: impl Into<String>, namespace: impl Into<String>) -> Self {
        RuneFile {
            name: name.into(),
            namespace: namespace.into(),
            overridden: false,
            scope: None,
            version: None,
            imports: Vec::new(),
            configurations: Vec::new(),
            elements: Vec::new(),
        }
    }
}

/// A file's `scope` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneScope {
    /// The scope name.
    pub name: String,
    /// Its definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

/// One `import` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneImport {
    /// The imported namespace, with a trailing `.*` for a wildcard.
    pub imported_namespace: String,
    /// Whether the import is a wildcard.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wildcard: bool,
    /// The `as` alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace_alias: Option<String>,
}

/// A root-type configuration (`qualifiedType Event|Product root <Type>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Configuration {
    /// The qualifiable type.
    pub q_type: QualifiableType,
    /// The root type.
    pub root: RuneTypeRef,
}

/// The qualifiable types of a [`Configuration`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QualifiableType {
    /// `Event`.
    Event,
    /// `Product`.
    Product,
}

/// A type reference: the written name and its resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneTypeRef {
    /// The name as written (possibly qualified).
    pub name: String,
    /// Type-call arguments (`string(maxLength: 3)`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<TypeArgument>,
    /// The resolved target's fully qualified name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
}

/// One type-call argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeArgument {
    /// The parameter name.
    pub parameter: String,
    /// The argument value.
    pub value: ArgumentValue,
}

/// A type-call argument value. Adjacently tagged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum ArgumentValue {
    /// A reference to another parameter or symbol.
    Reference(String),
    /// An integer literal.
    Int(i128),
    /// A number literal, as written.
    Number(String),
    /// A string literal (unescaped).
    String(String),
    /// A boolean literal.
    Boolean(bool),
}

/// An annotation reference (`[metadata key]`, `[docReference …]`, …).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationRef {
    /// The annotation as written and resolved.
    pub annotation: NamedTarget,
    /// The annotation attribute (`[metadata key]` → `key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribute: Option<String>,
    /// The qualifiers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub qualifiers: Vec<AnnotationQualifier>,
}

/// A name plus its resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedTarget {
    /// The name as written.
    pub name: String,
    /// The resolved target's fully qualified name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
}

/// One annotation qualifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationQualifier {
    /// The qualifier name.
    pub name: String,
    /// The qualifier value.
    pub value: QualifierValue,
}

/// An annotation qualifier value. Adjacently tagged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum QualifierValue {
    /// A string value.
    String(String),
    /// A path value: a data type and an attribute path.
    Path(QualifierPath),
}

/// The payload of [`QualifierValue::Path`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualifierPath {
    /// The data type.
    pub data: String,
    /// The attribute path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<String>,
}

/// A `[docReference …]` regulatory reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocReference {
    /// The `for` path, when the reference targets a nested attribute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_path: Option<Vec<String>>,
    /// The regulatory body.
    pub body: String,
    /// The corpora.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corpora: Vec<String>,
    /// The segments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<DocSegment>,
    /// The rationales.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rationales: Vec<Rationale>,
    /// The structured provision text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_provision: Option<String>,
    /// The provision text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provision: Option<String>,
    /// `reportedField`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reported_field: bool,
}

/// One `(segmentName "segmentRef")` pair of a [`DocReference`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocSegment {
    /// The segment name.
    pub segment: String,
    /// The segment reference text.
    pub reference: String,
}

/// A doc-reference rationale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rationale {
    /// The rationale text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    /// The rationale author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale_author: Option<String>,
}

/// A rule reference on an attribute (`[ruleReference R]`, or `empty`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleReference {
    /// The rule's qualified name when resolved, else as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// `ruleReference empty`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub empty: bool,
}

/// An attribute's cardinality: `min..max`, `max` absent for `*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cardinality {
    /// The lower bound.
    pub min: u32,
    /// The upper bound; absent when unbounded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
}

/// An attribute of a type, annotation, or function signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    /// The attribute name.
    pub name: String,
    /// `override`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub r#override: bool,
    /// The attribute type.
    pub r#type: RuneTypeRef,
    /// The cardinality.
    pub cardinality: Cardinality,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// `[label …]` annotations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Rule references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rule_references: Vec<RuleReference>,
    /// Doc references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doc_references: Vec<DocReference>,
}

/// A `condition` (or `post-condition`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    /// The condition name (anonymous conditions have none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// Doc references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doc_references: Vec<DocReference>,
    /// The checked expression.
    pub expression: RuneExpr,
}

/// A type parameter of an alias or basic type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeParameter {
    /// The parameter name.
    pub name: String,
    /// The parameter type.
    pub r#type: RuneTypeRef,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

/// A model element. Adjacently tagged: `{"type": "data", "value": {…}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum RuneElement {
    /// `type` (`Data`).
    Data(Data),
    /// `choice` (`Choice`, a `Data` with choice semantics).
    Choice(Data),
    /// `enum` (`RosettaEnumeration`).
    Enumeration(Enumeration),
    /// `annotation` (`Annotation`).
    Annotation(Annotation),
    /// `typeAlias` (`RosettaTypeAlias`).
    TypeAlias(TypeAlias),
    /// `basicType` (`RosettaBasicType`).
    BasicType(BasicType),
    /// `recordType` (`RosettaRecordType`).
    RecordType(RecordType),
    /// `library function` (`RosettaExternalFunction`).
    LibraryFunction(LibraryFunction),
    /// `func` (`Function`).
    Function(Function),
    /// `reporting rule` / `eligibility rule` (`RosettaRule`).
    Rule(Rule),
    /// `report` (`RosettaReport`).
    Report(Report),
    /// `rule source` (`RosettaExternalRuleSource`).
    ExternalRuleSource(ExternalRuleSource),
    /// `schema`.
    Schema(Schema),
    /// `body` (`RosettaBody`).
    Body(Body),
    /// `corpus` (`RosettaCorpus`).
    Corpus(Corpus),
    /// `segment` (`RosettaSegment`).
    Segment(Segment),
    /// `metaType` (`RosettaMetaType`).
    MetaType(MetaType),
}

impl RuneElement {
    /// The element's wire tag (`"data"`, `"typeAlias"`, …).
    pub fn tag(&self) -> &'static str {
        match self {
            RuneElement::Data(_) => "data",
            RuneElement::Choice(_) => "choice",
            RuneElement::Enumeration(_) => "enumeration",
            RuneElement::Annotation(_) => "annotation",
            RuneElement::TypeAlias(_) => "typeAlias",
            RuneElement::BasicType(_) => "basicType",
            RuneElement::RecordType(_) => "recordType",
            RuneElement::LibraryFunction(_) => "libraryFunction",
            RuneElement::Function(_) => "function",
            RuneElement::Rule(_) => "rule",
            RuneElement::Report(_) => "report",
            RuneElement::ExternalRuleSource(_) => "externalRuleSource",
            RuneElement::Schema(_) => "schema",
            RuneElement::Body(_) => "body",
            RuneElement::Corpus(_) => "corpus",
            RuneElement::Segment(_) => "segment",
            RuneElement::MetaType(_) => "metaType",
        }
    }

    /// The declared name; `None` for an (anonymous) report.
    pub fn name(&self) -> Option<&str> {
        Some(match self {
            RuneElement::Data(d) | RuneElement::Choice(d) => &d.name,
            RuneElement::Enumeration(e) => &e.name,
            RuneElement::Annotation(a) => &a.name,
            RuneElement::TypeAlias(t) => &t.name,
            RuneElement::BasicType(b) => &b.name,
            RuneElement::RecordType(r) => &r.name,
            RuneElement::LibraryFunction(f) => &f.name,
            RuneElement::Function(f) => &f.name,
            RuneElement::Rule(r) => &r.name,
            RuneElement::Report(_) => return None,
            RuneElement::ExternalRuleSource(s) => &s.name,
            RuneElement::Schema(s) => &s.name,
            RuneElement::Body(b) => &b.name,
            RuneElement::Corpus(c) => &c.name,
            RuneElement::Segment(s) => &s.name,
            RuneElement::MetaType(m) => &m.name,
        })
    }

    /// The element's definition text, when it carries one.
    pub fn definition(&self) -> Option<&str> {
        match self {
            RuneElement::Data(d) | RuneElement::Choice(d) => d.definition.as_deref(),
            RuneElement::Enumeration(e) => e.definition.as_deref(),
            RuneElement::Annotation(a) => a.definition.as_deref(),
            RuneElement::TypeAlias(t) => t.definition.as_deref(),
            RuneElement::BasicType(b) => b.definition.as_deref(),
            RuneElement::RecordType(r) => r.definition.as_deref(),
            RuneElement::LibraryFunction(f) => f.definition.as_deref(),
            RuneElement::Function(f) => f.definition.as_deref(),
            RuneElement::Rule(r) => r.definition.as_deref(),
            RuneElement::Schema(s) => s.definition.as_deref(),
            RuneElement::Body(b) => b.definition.as_deref(),
            RuneElement::Corpus(c) => c.definition.as_deref(),
            RuneElement::Report(_)
            | RuneElement::ExternalRuleSource(_)
            | RuneElement::Segment(_)
            | RuneElement::MetaType(_) => None,
        }
    }
}

/// The payload of [`RuneElement::Data`] and [`RuneElement::Choice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    /// The type name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// `extends`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_type: Option<RuneTypeRef>,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// Doc references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doc_references: Vec<DocReference>,
    /// The attributes (choice options for a choice).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<Attribute>,
    /// The conditions (a condition-less choice carries the derived one-of).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

/// The payload of [`RuneElement::Enumeration`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enumeration {
    /// The enumeration name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// `extends`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_type: Option<RuneTypeRef>,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// Doc references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doc_references: Vec<DocReference>,
    /// The values, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<EnumValue>,
}

/// One enumeration value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumValue {
    /// The value name.
    pub name: String,
    /// The `displayName`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// Doc references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doc_references: Vec<DocReference>,
}

/// The payload of [`RuneElement::Annotation`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    /// The annotation name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The `prefix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// The annotation attributes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<Attribute>,
}

/// The payload of [`RuneElement::TypeAlias`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeAlias {
    /// The alias name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The type parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<TypeParameter>,
    /// The aliased type.
    pub r#type: RuneTypeRef,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// The conditions; the parameters are in scope (RN20).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

/// The payload of [`RuneElement::BasicType`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BasicType {
    /// The type name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The type parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<TypeParameter>,
}

/// The payload of [`RuneElement::RecordType`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordType {
    /// The type name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The record features.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<RecordFeature>,
}

/// One record-type feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordFeature {
    /// The feature name.
    pub name: String,
    /// The feature type.
    pub r#type: RuneTypeRef,
}

/// The payload of [`RuneElement::LibraryFunction`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFunction {
    /// The function name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<LibraryParameter>,
    /// The return type.
    pub return_type: RuneTypeRef,
}

/// One library-function parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryParameter {
    /// The parameter name.
    pub name: String,
    /// The parameter type.
    pub r#type: RuneTypeRef,
    /// Whether the parameter is multi-valued.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_array: bool,
}

/// The payload of [`RuneElement::Function`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Function {
    /// The function name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// `func … extends`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_function: Option<RuneTypeRef>,
    /// Transform annotations (`[ingest …]`, `[projection …]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transform: Vec<Transform>,
    /// The dispatch head (`func F(attr: Enum->Value)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<Dispatch>,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
    /// Doc references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doc_references: Vec<DocReference>,
    /// The inputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Attribute>,
    /// The output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Attribute>,
    /// `alias` shortcuts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shortcuts: Vec<Shortcut>,
    /// Pre-conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    /// `set`/`add` operations, in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<Operation>,
    /// Post-conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_conditions: Vec<Condition>,
}

/// A function transform annotation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transform {
    /// `ingest`, `enrich`, or `projection`.
    pub kind: String,
    /// The target: a schema's qualified name, or a `SerializationFormat`
    /// literal as `<enum FQN>.<VALUE>`; the written name when unresolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// A function's dispatch head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dispatch {
    /// The dispatched input.
    pub attribute: String,
    /// The enumeration.
    pub enumeration: String,
    /// The enumeration value.
    pub value: String,
}

/// A function `alias`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    /// The alias name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The aliased expression.
    pub expression: RuneExpr,
}

/// A function `set`/`add` operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// `add` (else `set`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub add: bool,
    /// The assigned root (the output or an alias).
    pub assign_root: String,
    /// The feature path below the root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// The assigned expression.
    pub expression: RuneExpr,
}

/// The payload of [`RuneElement::Rule`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// The rule name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// An eligibility rule (else a reporting rule).
    #[serde(default, skip_serializing_if = "is_false")]
    pub eligibility: bool,
    /// The input type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<RuneTypeRef>,
    /// The rule expression.
    pub expression: RuneExpr,
}

/// The payload of [`RuneElement::Report`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// The regulatory reference.
    pub regulatory_body: RegulatoryBody,
    /// The eligibility rules' qualified names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eligibility_rules: Vec<String>,
    /// The report input type.
    pub input_type: RuneTypeRef,
    /// The report type's qualified name.
    pub report_type: String,
    /// The rule source's qualified name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_source: Option<String>,
}

/// A report's regulatory reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegulatoryBody {
    /// The body's qualified name.
    pub body: String,
    /// The corpora's qualified names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corpora: Vec<String>,
    /// The segments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<DocSegment>,
}

/// The payload of [`RuneElement::ExternalRuleSource`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalRuleSource {
    /// The source name.
    pub name: String,
    /// `extends`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_source: Option<RuneTypeRef>,
    /// The per-class rule overrides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_classes: Vec<ExternalClass>,
}

/// One class block of an [`ExternalRuleSource`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalClass {
    /// The data type.
    pub data: RuneTypeRef,
    /// The attribute overrides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<ExternalAttribute>,
}

/// One attribute override of an [`ExternalClass`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAttribute {
    /// `+` (add) or `-` (remove).
    pub operator: String,
    /// The attribute name.
    pub attribute: String,
    /// Rule references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rule_references: Vec<RuleReference>,
}

/// The payload of [`RuneElement::Schema`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    /// The schema name.
    pub name: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// The serialization format, as written.
    pub format: String,
    /// Annotation references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationRef>,
}

/// The payload of [`RuneElement::Body`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Body {
    /// The body name.
    pub name: String,
    /// The body type.
    pub body_type: String,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

/// The payload of [`RuneElement::Corpus`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Corpus {
    /// The corpus name.
    pub name: String,
    /// The corpus type.
    pub corpus_type: String,
    /// The display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The owning body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The definition text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

/// The payload of [`RuneElement::Segment`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    /// The segment name.
    pub name: String,
}

/// The payload of [`RuneElement::MetaType`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaType {
    /// The meta-type name.
    pub name: String,
    /// The meta-type's type.
    pub r#type: RuneTypeRef,
}

/// A Rune expression. Adjacently tagged: `{"type": "binary", "value": {…}}`.
///
/// Unary operations (`count`, `distinct`, …) carry their argument directly
/// as the payload; every other variant carries a payload struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum RuneExpr {
    /// `True` / `False`.
    Boolean(bool),
    /// A string literal (unescaped).
    String(String),
    /// A number literal, as written.
    Number(String),
    /// An integer literal, as written.
    Int(String),
    /// `[a, b, …]`.
    List(Vec<RuneExpr>),
    /// A name, possibly called (`F(a, b)`).
    SymbolReference(SymbolReference),
    /// `item`.
    ImplicitVariable,
    /// `receiver -> feature`.
    FeatureCall(FeatureCall),
    /// `receiver ->> feature`.
    DeepFeatureCall(FeatureCall),
    /// A binary operation: arithmetic, logical, equality, comparison,
    /// `contains`, `disjoint`, `default`.
    Binary(Binary),
    /// `left join right`.
    Join(Join),
    /// `if … then … else …`.
    Conditional(Conditional),
    /// `(a, b) only exists`.
    OnlyExists(OnlyExists),
    /// `x exists` (with a `single`/`multiple` modifier).
    Exists(Exists),
    /// `x is absent`.
    Absent(Box<RuneExpr>),
    /// `x only-element`.
    OnlyElement(Box<RuneExpr>),
    /// `x count`.
    Count(Box<RuneExpr>),
    /// `x flatten`.
    Flatten(Box<RuneExpr>),
    /// `x distinct`.
    Distinct(Box<RuneExpr>),
    /// `x reverse`.
    Reverse(Box<RuneExpr>),
    /// `x first`.
    First(Box<RuneExpr>),
    /// `x last`.
    Last(Box<RuneExpr>),
    /// `x sum`.
    Sum(Box<RuneExpr>),
    /// `x as-key`.
    AsKey(Box<RuneExpr>),
    /// `x one-of`.
    OneOf(Box<RuneExpr>),
    /// `x required|optional choice a, b`.
    Choice(Choice),
    /// `x to-string`.
    ToString(Box<RuneExpr>),
    /// `x to-number`.
    ToNumber(Box<RuneExpr>),
    /// `x to-int`.
    ToInt(Box<RuneExpr>),
    /// `x to-time`.
    ToTime(Box<RuneExpr>),
    /// `x to-enum E`.
    ToEnum(ToEnum),
    /// `x to-date`.
    ToDate(Box<RuneExpr>),
    /// `x to-date-time`.
    ToDateTime(Box<RuneExpr>),
    /// `x to-zoned-date-time`.
    ToZonedDateTime(Box<RuneExpr>),
    /// `x switch …`.
    Switch(Switch),
    /// `x with-meta { … }`.
    WithMeta(WithMeta),
    /// `x as T`.
    As(As),
    /// `x then [ … ]`.
    Then(Functional),
    /// `x filter [ … ]`.
    Filter(Functional),
    /// `x extract [ … ]`.
    Map(Functional),
    /// `x reduce [ … ]`.
    Reduce(Functional),
    /// `x sort [ … ]`.
    Sort(Functional),
    /// `x min [ … ]`.
    Min(Functional),
    /// `x max [ … ]`.
    Max(Functional),
    /// `T { key: value, … }`.
    Constructor(Constructor),
}

/// The payload of [`RuneExpr::SymbolReference`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolReference {
    /// The symbol as written.
    pub symbol: String,
    /// Whether an argument list was written (`F()` vs `F`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub explicit: bool,
    /// The call arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<RuneExpr>,
}

/// The payload of [`RuneExpr::FeatureCall`] and [`RuneExpr::DeepFeatureCall`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureCall {
    /// The receiver.
    pub receiver: Box<RuneExpr>,
    /// The feature name (absent when the source omitted it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

/// The payload of [`RuneExpr::Binary`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binary {
    /// The operator, as Rune spells it.
    pub op: String,
    /// The cardinality modifier of an equality or comparison
    /// (`none`/`any`/`all`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_mod: Option<String>,
    /// The left operand.
    pub left: Box<RuneExpr>,
    /// The right operand.
    pub right: Box<RuneExpr>,
}

/// The payload of [`RuneExpr::Join`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Join {
    /// The joined values.
    pub left: Box<RuneExpr>,
    /// The separator.
    pub right: Box<RuneExpr>,
    /// Whether the separator was written.
    #[serde(default, skip_serializing_if = "is_false")]
    pub explicit_separator: bool,
}

/// The payload of [`RuneExpr::Conditional`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conditional {
    /// The condition.
    pub r#if: Box<RuneExpr>,
    /// The `then` branch.
    pub then: Box<RuneExpr>,
    /// The `else` branch (an empty list when absent).
    pub r#else: Box<RuneExpr>,
    /// Whether an `else` was written.
    #[serde(default, skip_serializing_if = "is_false")]
    pub full: bool,
}

/// The payload of [`RuneExpr::OnlyExists`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlyExists {
    /// The paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<RuneExpr>,
    /// Whether the paths were parenthesized.
    #[serde(default, skip_serializing_if = "is_false")]
    pub parentheses: bool,
}

/// The payload of [`RuneExpr::Exists`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exists {
    /// `none`, `single`, or `multiple`.
    pub modifier: String,
    /// The checked value.
    pub argument: Box<RuneExpr>,
}

/// The payload of [`RuneExpr::Choice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// `required` or `optional`.
    pub necessity: String,
    /// The attribute names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<String>,
    /// The checked value.
    pub argument: Box<RuneExpr>,
}

/// The payload of [`RuneExpr::ToEnum`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToEnum {
    /// The target enumeration, as written.
    pub enumeration: String,
    /// The converted value.
    pub argument: Box<RuneExpr>,
}

/// The payload of [`RuneExpr::Switch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Switch {
    /// The switched value.
    pub argument: Box<RuneExpr>,
    /// The cases, in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<SwitchCase>,
}

/// One `switch` case; a guard-less case is the `default`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchCase {
    /// The guard; absent for the `default` case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<SwitchGuard>,
    /// The case result.
    pub expression: RuneExpr,
}

/// A `switch` case guard. Adjacently tagged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum SwitchGuard {
    /// A literal guard.
    Literal(Box<RuneExpr>),
    /// A reference guard (an enum value or a choice option), as written.
    Reference(String),
}

/// The payload of [`RuneExpr::WithMeta`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WithMeta {
    /// The value.
    pub argument: Box<RuneExpr>,
    /// The meta entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<KeyValue>,
}

/// A `key: value` pair of a `with-meta` or a constructor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyValue {
    /// The key.
    pub key: String,
    /// The value.
    pub value: RuneExpr,
}

/// The payload of [`RuneExpr::As`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct As {
    /// The target type, as written.
    pub r#type: String,
    /// The converted value.
    pub argument: Box<RuneExpr>,
}

/// The payload of the functional operations ([`RuneExpr::Then`],
/// [`RuneExpr::Filter`], [`RuneExpr::Map`], …).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Functional {
    /// The input value.
    pub argument: Box<RuneExpr>,
    /// The inline function; absent for a bare `min`/`max`/`sort`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<InlineFunction>,
}

/// An inline function (`[ a, b | body ]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineFunction {
    /// The declared parameters (empty for the implicit `item`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<String>,
    /// The body.
    pub body: Box<RuneExpr>,
}

/// The payload of [`RuneExpr::Constructor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Constructor {
    /// The constructed type, as written (never resolved).
    pub r#type: ConstructorType,
    /// The `key: value` pairs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<KeyValue>,
    /// `...` (every unset attribute empty).
    #[serde(default, skip_serializing_if = "is_false")]
    pub implicit_empty: bool,
}

/// The type of a [`Constructor`], as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructorType {
    /// The type name.
    pub name: String,
    /// Type-call arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<TypeArgument>,
}

/// A resolution diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneDiagnostic {
    /// `error` or `warning`.
    pub severity: RuneSeverity,
    /// The registry code (`E0520`, …; `pherolang explain`).
    pub code: String,
    /// The message.
    pub message: String,
    /// The file the diagnostic is in.
    pub file: String,
    /// Where in the model it applies (`type Foo.attributes[2]`).
    pub path: String,
    /// The source range, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<SourceRange>,
}

/// A diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuneSeverity {
    /// A problem that fails the compile.
    Error,
    /// A suspicious construct.
    Warning,
}

/// A source range: 1-based lines, character (Unicode scalar) columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRange {
    /// The start position.
    pub start: SourcePosition,
    /// The end position.
    pub end: SourcePosition,
}

/// A source position: 1-based line and character column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePosition {
    /// The 1-based line.
    pub line: u32,
    /// The 1-based character column.
    pub column: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_artifact_is_minimal() {
        assert_eq!(
            RuneModel::new().to_json().unwrap(),
            r#"{"formatVersion":1}"#
        );
    }

    #[test]
    fn the_version_gate_rejects_other_versions() {
        assert!(RuneModel::from_json(r#"{"formatVersion":0}"#).is_err());
        assert!(RuneModel::from_json(r#"{"files":[]}"#).is_err());
        assert_eq!(
            RuneModel::from_json(r#"{"formatVersion":1}"#).unwrap(),
            RuneModel::new()
        );
    }

    #[test]
    fn elements_and_expressions_are_adjacently_tagged() {
        let element = RuneElement::Data(Data {
            name: "Trade".into(),
            definition: None,
            super_type: None,
            annotations: Vec::new(),
            doc_references: Vec::new(),
            attributes: Vec::new(),
            conditions: vec![Condition {
                name: Some("Positive".into()),
                definition: None,
                annotations: Vec::new(),
                doc_references: Vec::new(),
                expression: RuneExpr::Exists(Exists {
                    modifier: "none".into(),
                    argument: Box::new(RuneExpr::ImplicitVariable),
                }),
            }],
        });
        let json = serde_json::to_string(&element).unwrap();
        assert_eq!(
            json,
            r#"{"type":"data","value":{"name":"Trade","conditions":[{"name":"Positive","expression":{"type":"exists","value":{"modifier":"none","argument":{"type":"implicitVariable"}}}}]}}"#
        );
        let back: RuneElement = serde_json::from_str(&json).unwrap();
        assert_eq!(back, element);
    }
}
