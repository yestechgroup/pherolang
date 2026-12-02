//! The `.rosetta` (Rune) editor features that the graph alone does not
//! cover (RN15, pherolang#406).
//!
//! Definition, references, rename and document symbols are the graph
//! snapshot's (`graph.rs`), like every other surface. This module adds what
//! needs the Rune resolver or the model JSON:
//!
//! - **Rename names** ([`validate_new_name`]): the Xtext `ID` shape, and no
//!   Rune or Rust keyword (renamed elements surface as identifiers in
//!   generated bindings).
//! - **Hover facts** ([`entry_facts`]): an element's `<"…">` definition, an
//!   attribute's resolved type and cardinality, an enum value's display
//!   name, read from the file's own `files[]` entry of its `RuneModel`
//!   artifact.
//! - **Built-in hover** ([`builtin_hover`]): a reference into the built-in
//!   library (`com.rosetta.model`) has no graph node and no location, but it
//!   still hovers with its kind, qualified name and definition.
//! - **Completion** ([`completion`]): a port of sigil-lsp's parse-free
//!   context classification (annotation names and attributes inside `[`,
//!   attribute types in a type body, `displayName` in an enum body,
//!   top-level keywords), reading the resolver's visible-name queries.
//!
//! The resolver state is the memo's last compilation that resolved
//! (`graph::RuneState`), so completion keeps working while the buffer does
//! not parse.

use phero_ir::rune::{RuneElement, RuneFile};
use phero_rune_model::SemanticElement;
use phero_rune_resolve::{Resolution, VisibleName, LIB_NAMESPACE};
use tower_lsp_server::ls_types::*;

/// Rune's Xtext-reserved keyword tokens, owned by `phero-syntax` (ADR 0003:
/// no word list outside the parser crate).
const RUNE_KEYWORDS: &[&str] = phero_syntax::words::RUNE_RESERVED_WORDS;

/// Rust keywords (strict, 2018 and 2024 reserved): renamed model elements
/// surface as identifiers in generated bindings, so names like `fn` or
/// `trait` would break downstream code generation.
const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Rejects an invalid Rune rename target name: an empty name, anything
/// outside the Xtext `ID` shape `[A-Za-z_][A-Za-z0-9_]*` (the `^` escape is
/// source spelling, not part of a name, so a proposed `^enum` is illegal),
/// and Rune or Rust keywords. There is no auto-escaping.
pub(super) fn validate_new_name(new_name: &str) -> Result<(), String> {
    if new_name.is_empty() {
        return Err("the new name is empty".to_string());
    }
    let valid_shape = {
        let mut chars = new_name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if !valid_shape {
        return Err(format!(
            "'{new_name}' is not a valid Rune identifier (expected [A-Za-z_][A-Za-z0-9_]*)"
        ));
    }
    if RUNE_KEYWORDS.contains(&new_name) || RUST_KEYWORDS.contains(&new_name) {
        return Err(format!("'{new_name}' is a reserved keyword"));
    }
    Ok(())
}

// ---- backend entry points ---------------------------------------------------

impl super::PheroBackend {
    /// `textDocument/completion` on an open `.rosetta` document: the
    /// current buffer classified against the memo's last resolving
    /// compilation ([`completion`]).
    pub(super) fn rune_completion(
        &self,
        uri: &Uri,
        position: Position,
    ) -> Option<CompletionResponse> {
        let text = self.documents.lock().unwrap().get(uri)?.text.clone();
        let offset = self.positions(&text).offset_for(position);
        let state = self.rune_state(uri);
        let resolution = state
            .as_ref()
            .and_then(|state| state.compilation.resolution.clone());
        let key = state.as_ref().map_or_else(
            || {
                uri.to_file_path()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            },
            |state| state.key.clone(),
        );
        Some(CompletionResponse::List(completion(
            &text,
            offset,
            resolution.as_deref(),
            &key,
        )))
    }

    /// `workspace/symbol`: a case-insensitive substring match over the
    /// declarations of the graph snapshots of every directory with an open
    /// document, every surface's (RN15). An empty query matches everything.
    /// The built-in Rune library has no file, so it is never a result.
    pub(super) fn workspace_symbols(&self, query: &str) -> Vec<SymbolInformation> {
        let directories: std::collections::BTreeMap<std::path::PathBuf, Uri> = {
            let documents = self.documents.lock().unwrap();
            documents
                .iter()
                .filter(|(_, document)| super::graph::in_snapshot(document.surface))
                .filter_map(|(uri, _)| {
                    let directory = uri.to_file_path()?.parent()?.to_path_buf();
                    Some((directory, uri.clone()))
                })
                .collect()
        };
        let needle = query.to_lowercase();
        let mut symbols = Vec::new();
        for uri in directories.values() {
            let Some(snapshot) = self.graph_snapshot(uri) else {
                continue;
            };
            for file in &snapshot.files {
                let map = self.positions(&file.text);
                for definition in &file.index.definitions {
                    if !definition.name.to_lowercase().contains(&needle) {
                        continue;
                    }
                    let (container, simple) = match definition.name.rsplit_once('.') {
                        Some((container, simple)) => (Some(container.to_string()), simple),
                        None => (None, definition.name.as_str()),
                    };
                    #[allow(deprecated)] // `SymbolInformation::deprecated` must be set
                    symbols.push(SymbolInformation {
                        name: simple.to_string(),
                        kind: super::graph::lsp_kind(&definition.kind),
                        tags: None,
                        deprecated: None,
                        location: Location {
                            uri: file.uri.clone(),
                            range: map.range_for(definition.name_span),
                        },
                        container_name: container,
                    });
                }
            }
        }
        symbols.sort_by(|left, right| {
            (&left.name, &left.container_name).cmp(&(&right.name, &right.container_name))
        });
        symbols
    }
}

// ---- hover ------------------------------------------------------------------

/// The extra hover lines of a Rune node, read from its file's typed
/// `files[]` entry: the element's definition, an attribute's type and cardinality, an
/// enum value's display name. `name` is the node's namespace-qualified name.
pub(super) fn entry_facts(entry: &RuneFile, kind: &str, name: &str) -> Vec<String> {
    use phero_ir::graph::kinds;

    let local = name
        .strip_prefix(entry.namespace.as_str())
        .and_then(|rest| rest.strip_prefix('.'))
        .unwrap_or(name);
    let element_named = |element_name: &str| {
        entry
            .elements
            .iter()
            .find(|element| element.name() == Some(element_name))
    };
    let mut lines = Vec::new();
    match kind {
        kinds::RUNE_ATTRIBUTE | kinds::RUNE_ENUM_VALUE => {
            let Some((owner, member)) = local.rsplit_once('.') else {
                return lines;
            };
            let Some(element) = element_named(owner) else {
                return lines;
            };
            let definition = if kind == kinds::RUNE_ATTRIBUTE {
                let attributes = match element {
                    RuneElement::Data(data) | RuneElement::Choice(data) => &data.attributes,
                    RuneElement::Annotation(annotation) => &annotation.attributes,
                    _ => return lines,
                };
                let Some(attribute) = attributes.iter().find(|a| a.name == member) else {
                    return lines;
                };
                let ty = attribute
                    .r#type
                    .resolved
                    .as_deref()
                    .unwrap_or(attribute.r#type.name.as_str());
                let cardinality = &attribute.cardinality;
                let upper = cardinality
                    .max
                    .map_or_else(|| "*".to_string(), |max| max.to_string());
                lines.push(format!("type: `{ty}` ({}..{upper})", cardinality.min));
                attribute.definition.as_deref()
            } else {
                let RuneElement::Enumeration(enumeration) = element else {
                    return lines;
                };
                let Some(value) = enumeration.values.iter().find(|v| v.name == member) else {
                    return lines;
                };
                if let Some(display) = &value.display {
                    lines.push(format!("display: \"{display}\""));
                }
                value.definition.as_deref()
            };
            push_definition(&mut lines, definition);
        }
        kinds::RUNE_NAMESPACE => {}
        _ => {
            if let Some(element) = element_named(local) {
                let super_type = match element {
                    RuneElement::Data(data) | RuneElement::Choice(data) => data.super_type.as_ref(),
                    RuneElement::Enumeration(enumeration) => enumeration.super_type.as_ref(),
                    _ => None,
                };
                if let Some(super_type) = super_type.and_then(|t| t.resolved.as_deref()) {
                    lines.push(format!("extends: `{super_type}`"));
                }
                push_definition(&mut lines, element.definition());
            }
        }
    }
    lines
}

/// Appends a `<"…">` definition as its own paragraph.
fn push_definition(lines: &mut Vec<String>, definition: Option<&str>) {
    if let Some(definition) = definition.map(str::trim).filter(|text| !text.is_empty()) {
        lines.push(String::new());
        lines.push(definition.to_string());
    }
}

/// The hover of a reference into the built-in library: it has no graph
/// node (the builtins are not user files), so the resolver supplies its
/// kind, qualified name and definition. `written` is the reference as
/// written; `annotation` selects the annotation scope.
pub(super) fn builtin_hover(
    resolution: &Resolution,
    file: &str,
    written: &str,
    annotation: bool,
) -> Option<String> {
    let visible = if annotation {
        resolution.visible_annotations(file)
    } else {
        resolution.visible_types(file)
    };
    let target = visible.iter().find(|name| {
        (name.name == written || name.fqn == written)
            && name.fqn.starts_with(&format!("{LIB_NAMESPACE}."))
    })?;
    let element = resolution.element(target.element);
    let mut markdown = format!("**{}** `{}`", element_kind(element), target.fqn);
    if let Some(definition) = element_definition(element) {
        markdown.push_str("\n\n---\n\n");
        markdown.push_str(definition.trim());
    }
    markdown.push_str("\n\n*Rune built-in library*");
    Some(markdown)
}

/// The Rune keyword naming an element's kind, as sigil-lsp rendered it.
fn element_kind(element: &SemanticElement) -> &'static str {
    match element {
        SemanticElement::Data(d) if d.is_choice => "choice",
        SemanticElement::Data(_) => "type",
        SemanticElement::Enumeration(_) => "enum",
        SemanticElement::Annotation(_) => "annotation",
        SemanticElement::TypeAlias(_) => "typeAlias",
        SemanticElement::BasicType(_) => "basicType",
        SemanticElement::RecordType(_) => "recordType",
        SemanticElement::LibraryFunction(_) => "library function",
        SemanticElement::Function(f) if f.dispatch.is_some() => "dispatch function",
        SemanticElement::Function(_) => "function",
        SemanticElement::Rule(r) if r.eligibility => "eligibility rule",
        SemanticElement::Rule(_) => "reporting rule",
        SemanticElement::Report(_) => "report",
        SemanticElement::ExternalRuleSource(_) => "rule source",
        SemanticElement::Schema(_) => "schema",
        SemanticElement::Body(_) => "body",
        SemanticElement::Corpus(_) => "corpus",
        SemanticElement::Segment(_) => "segment",
        SemanticElement::MetaType(_) => "metaType",
    }
}

/// An element's `<"…">` definition.
fn element_definition(element: &SemanticElement) -> Option<String> {
    match element {
        SemanticElement::Data(d) => d.definition.clone(),
        SemanticElement::Enumeration(e) => e.definition.clone(),
        SemanticElement::Annotation(a) => a.definition.clone(),
        SemanticElement::TypeAlias(t) => t.definition.clone(),
        SemanticElement::BasicType(b) => b.definition.clone(),
        SemanticElement::RecordType(r) => r.definition.clone(),
        SemanticElement::LibraryFunction(f) => f.definition.clone(),
        SemanticElement::Function(f) => f.definition.clone(),
        SemanticElement::Rule(r) => r.definition.clone(),
        SemanticElement::Schema(s) => s.definition.clone(),
        SemanticElement::Body(b) => b.definition.clone(),
        SemanticElement::Corpus(c) => c.definition.clone(),
        SemanticElement::Report(_)
        | SemanticElement::ExternalRuleSource(_)
        | SemanticElement::Segment(_)
        | SemanticElement::MetaType(_) => None,
    }
}

// ---- completion -------------------------------------------------------------

/// The element keywords offered at top level.
const TOP_LEVEL_KEYWORDS: &[&str] = &[
    "annotation",
    "basicType",
    "choice",
    "enum",
    "import",
    "isEvent root",
    "isProduct root",
    "library function",
    "namespace",
    "override namespace",
    "recordType",
    "type",
    "typeAlias",
];

/// What the cursor is completing, derived from the current line prefix and
/// the enclosing element.
#[derive(Debug, PartialEq, Eq)]
enum CompletionContext {
    /// Inside `[` before or while typing the annotation name.
    AnnotationName { partial: String },
    /// Inside `[annotation ` — completing one of its attributes.
    AnnotationAttribute {
        annotation_fqn: String,
        partial: String,
    },
    /// After an attribute name — completing a type reference.
    TypeRef { partial: String },
    /// Inside an enum body, after a value name — only `displayName` fits.
    EnumValueSuffix,
    /// Top level — element keywords.
    TopLevel { partial: String },
    /// Nothing useful to offer.
    None,
}

/// `textDocument/completion` for a `.rosetta` document. `text` is the
/// current buffer, `offset` the cursor's byte offset, `resolution` the
/// last compilation that resolved and `file` the key it names this
/// document by. With no resolution yet, only keywords are offered.
pub(super) fn completion(
    text: &str,
    offset: usize,
    resolution: Option<&Resolution>,
    file: &str,
) -> CompletionList {
    let mut items: Vec<CompletionItem> = Vec::new();
    match completion_context(text, offset, resolution, file) {
        CompletionContext::AnnotationName { partial } => {
            for name in visible_names(resolution, text, file, true) {
                if name.name.starts_with(&partial) {
                    items.push(CompletionItem {
                        label: name.name,
                        kind: Some(CompletionItemKind::INTERFACE),
                        detail: Some(name.fqn),
                        ..CompletionItem::default()
                    });
                }
            }
        }
        CompletionContext::AnnotationAttribute {
            annotation_fqn,
            partial,
        } => {
            let attributes = resolution
                .map(|resolution| resolution.annotation_attributes(&annotation_fqn))
                .unwrap_or_default();
            for (attribute, definition) in attributes {
                if attribute.starts_with(&partial) {
                    items.push(CompletionItem {
                        label: attribute,
                        kind: Some(CompletionItemKind::FIELD),
                        detail: Some(annotation_fqn.clone()),
                        documentation: definition.map(Documentation::String),
                        ..CompletionItem::default()
                    });
                }
            }
        }
        CompletionContext::TypeRef { partial } => {
            for name in visible_names(resolution, text, file, false) {
                if name.name.starts_with(&partial) {
                    items.push(CompletionItem {
                        label: name.name,
                        kind: Some(CompletionItemKind::CLASS),
                        detail: Some(name.fqn),
                        ..CompletionItem::default()
                    });
                }
            }
        }
        CompletionContext::EnumValueSuffix => items.push(keyword_item("displayName")),
        CompletionContext::TopLevel { partial } => {
            for keyword in TOP_LEVEL_KEYWORDS {
                if keyword.starts_with(&partial) {
                    items.push(keyword_item(keyword));
                }
            }
        }
        CompletionContext::None => {}
    }
    items.sort_by(|left, right| left.label.cmp(&right.label));
    items.dedup_by(|left, right| left.label == right.label);
    CompletionList {
        is_incomplete: false,
        items,
    }
}

fn keyword_item(keyword: &str) -> CompletionItem {
    CompletionItem {
        label: keyword.to_string(),
        kind: Some(CompletionItemKind::KEYWORD),
        insert_text: Some(keyword.to_string()),
        ..CompletionItem::default()
    }
}

fn completion_context(
    text: &str,
    offset: usize,
    resolution: Option<&Resolution>,
    file: &str,
) -> CompletionContext {
    let offset = floor_char_boundary(text, offset);
    let line_start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    let prefix = &text[line_start..offset];
    let trimmed = prefix.trim_start();

    // 1. Inside an annotation bracket `[ ... ]` (no closing bracket yet).
    if let Some(bracket) = trimmed.find('[') {
        let after = &trimmed[bracket + 1..];
        if !after.contains(']') && !after.contains('"') {
            if after.trim().is_empty() {
                return CompletionContext::AnnotationName {
                    partial: String::new(),
                };
            }
            return match after.split_once(char::is_whitespace) {
                // `[metadata sc|` — completing one of metadata's attributes.
                Some((first, rest)) => {
                    let visible = visible_names(resolution, text, file, true);
                    match visible.iter().find(|v| v.name == first || v.fqn == first) {
                        Some(annotation) => CompletionContext::AnnotationAttribute {
                            annotation_fqn: annotation.fqn.clone(),
                            partial: rest.trim_start().to_string(),
                        },
                        None => CompletionContext::None,
                    }
                }
                // `[met|` — still typing the annotation name.
                None => CompletionContext::AnnotationName {
                    partial: after.to_string(),
                },
            };
        }
    }

    // The enclosing element decides between enum body, type body and top
    // level. This is deliberately parse-free: mid-typing the document
    // usually does not parse.
    match enclosing_by_text(text, offset) {
        Enclosing::EnumBody => {
            // After a complete value name (possibly trailing space) the
            // only useful next token is `displayName`.
            if trimmed.split_whitespace().next().is_some()
                && (trimmed.ends_with(char::is_whitespace) || last_two_words(trimmed).is_some())
            {
                return CompletionContext::EnumValueSuffix;
            }
            CompletionContext::None
        }
        Enclosing::TypeBody => match attribute_type_prefix(trimmed) {
            Some((first, partial)) => CompletionContext::TypeRef { partial }.guard(first),
            None => CompletionContext::None,
        },
        Enclosing::TopLevel => CompletionContext::TopLevel {
            partial: trailing_word(trimmed),
        },
    }
}

/// The largest char boundary at or below `offset`, clamped to the text.
fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Where the cursor sits, from the last zero-indent element keyword line
/// above it: `type`/`choice`/`annotation` open a body, `enum` an enum body,
/// everything else is top level.
#[derive(Debug)]
enum Enclosing {
    TypeBody,
    EnumBody,
    TopLevel,
}

fn enclosing_by_text(text: &str, offset: usize) -> Enclosing {
    const BODY_KEYWORDS: &[&str] = &["type", "choice", "annotation"];
    const TOP_KEYWORDS: &[&str] = &[
        "type",
        "choice",
        "enum",
        "annotation",
        "typeAlias",
        "basicType",
        "recordType",
        "library",
        "func",
        "import",
        "namespace",
        "isEvent",
        "isProduct",
        "override",
        "schema",
        "body",
        "corpus",
        "segment",
        "metaType",
        "report",
        "rule",
        "reporting",
    ];
    let mut enclosing = Enclosing::TopLevel;
    let mut consumed = 0usize;
    for line in text.split_inclusive('\n') {
        if consumed >= offset {
            break;
        }
        if !line.starts_with([' ', '\t']) {
            let first = line.split_whitespace().next().unwrap_or("");
            if TOP_KEYWORDS.contains(&first) {
                enclosing = if BODY_KEYWORDS.contains(&first) {
                    Enclosing::TypeBody
                } else if first == "enum" {
                    Enclosing::EnumBody
                } else {
                    Enclosing::TopLevel
                };
            }
        }
        consumed += line.len();
    }
    enclosing
}

impl CompletionContext {
    /// Validates the first word of an attribute line: an element keyword
    /// starts a new element rather than referencing a type.
    fn guard(self, first: &str) -> CompletionContext {
        const ELEMENT_KEYWORDS: &[&str] = &[
            "type",
            "choice",
            "enum",
            "annotation",
            "typeAlias",
            "basicType",
            "recordType",
            "library",
            "func",
            "condition",
            "import",
            "namespace",
        ];
        if ELEMENT_KEYWORDS.contains(&first) {
            CompletionContext::None
        } else {
            self
        }
    }
}

/// `(first word, trailing partial)` for attribute lines like `party Par|`
/// or `override party |`.
fn attribute_type_prefix(trimmed: &str) -> Option<(&str, String)> {
    let trimmed = trimmed.strip_prefix("override ").unwrap_or(trimmed);
    let (first, rest) = trimmed.split_once(char::is_whitespace)?;
    let first = first.trim_end();
    if !first
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
    {
        return None;
    }
    let partial = trailing_word(rest);
    // The partial must be the rest of the line (no cardinality yet).
    if rest.trim_end() != partial {
        return None;
    }
    Some((first, partial))
}

fn last_two_words(trimmed: &str) -> Option<(&str, &str)> {
    let mut words = trimmed.split_whitespace();
    Some((words.next()?, words.next()?))
}

/// The identifier-like word (letters, digits, `_`, `.`) ending the text.
fn trailing_word(text: &str) -> String {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_' || *c == '.')
        .last()
        .map_or(text.len(), |(index, _)| index);
    text[start..].to_string()
}

/// The names visible from `file` for completion. When the resolution does
/// not hold the file (it never compiled), the scope is the lenient one: the
/// built-in library plus the elements of the namespace the text declares.
fn visible_names(
    resolution: Option<&Resolution>,
    text: &str,
    file: &str,
    annotation: bool,
) -> Vec<VisibleName> {
    let Some(resolution) = resolution else {
        return Vec::new();
    };
    if resolution.files.iter().any(|f| f.name == file) {
        return if annotation {
            resolution.visible_annotations(file)
        } else {
            resolution.visible_types(file)
        };
    }
    let namespace = namespace_of_text(text);
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut flat = 0usize;
    for model_file in &resolution.files {
        for element in &model_file.elements {
            let wanted = if annotation {
                element.is_annotation()
            } else {
                element.is_type()
            };
            if wanted
                && (model_file.namespace == LIB_NAMESPACE
                    || namespace.as_deref() == Some(model_file.namespace.as_str()))
            {
                let simple = element.name().to_string();
                if seen.insert(simple.clone()) {
                    out.push(VisibleName {
                        name: simple,
                        fqn: resolution.element_names[flat].clone(),
                        element: phero_rune_resolve::ElementId(flat),
                    });
                }
            }
            flat += 1;
        }
    }
    out.sort_by(|left, right| left.name.cmp(&right.name));
    out
}

/// The namespace declared in a (possibly broken) document.
fn namespace_of_text(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("namespace")?;
        let name: String = rest
            .trim()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        (!name.is_empty()).then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_names_follow_the_rune_id_shape_and_avoid_keywords() {
        assert!(validate_new_name("Party").is_ok());
        assert!(validate_new_name("_x1").is_ok());
        assert!(validate_new_name("").is_err());
        assert!(validate_new_name("1x").is_err());
        assert!(validate_new_name("^enum").is_err());
        assert!(validate_new_name("enum").is_err());
        assert!(validate_new_name("fn").is_err());
    }

    fn context(text: &str) -> CompletionContext {
        completion_context(text, text.len(), None, "f.rosetta")
    }

    #[test]
    fn contexts_follow_the_line_prefix_and_the_enclosing_element() {
        assert_eq!(
            context("namespace a\ntype T:\n    x Par"),
            CompletionContext::TypeRef {
                partial: "Par".into()
            }
        );
        assert_eq!(
            context("namespace a\ntype T:\n    x int (1..1) [met"),
            CompletionContext::AnnotationName {
                partial: "met".into()
            }
        );
        assert_eq!(
            context("namespace a\nenum E:\n    ONE "),
            CompletionContext::EnumValueSuffix
        );
        assert_eq!(
            context("namespace a\nty"),
            CompletionContext::TopLevel {
                partial: "ty".into()
            }
        );
        // An element keyword on an indented line is not an attribute.
        assert_eq!(
            context("namespace a\ntype T:\n    type X"),
            CompletionContext::None
        );
        // A cardinality ends the type position.
        assert_eq!(
            context("namespace a\ntype T:\n    x int (1..1) "),
            CompletionContext::None
        );
    }

    #[test]
    fn an_offset_inside_a_character_never_panics() {
        let text = "namespace a\ntype T:\n    é";
        for offset in 0..=text.len() + 2 {
            let _ = completion_context(text, offset, None, "f.rosetta");
        }
    }
}
