//! Span index for `.rosetta` (Rune) sources (RN14, pherolang#405).
//!
//! Definitions mirror the graph's Rune nodes (`graph::rune`): the namespace,
//! every named element the graph emits (types, choices, enums, aliases,
//! basic and record types, functions, rules, annotations), the attributes of
//! types, choices and annotations, and enum values. Names are
//! namespace-qualified through [`ids::rune_name`], the graph's naming source,
//! and the element classification is the shared [`ids::rune_element_kind`]
//! table, so the two cannot drift.
//!
//! The Rune AST spans whole nodes, not names. A name span is recovered as the
//! identifier token inside its node's span, by binary search over the sorted
//! token table (the highlighter's technique, kept local because the driver
//! does not depend on `phero-highlight`).
//!
//! References carry `target_kinds` hints only: attribute type calls name
//! types or enums, `extends` names a super type or enum, and `[…]` names an
//! annotation.

use phero_ir::graph::kinds;
use phero_syntax::rune::ast::{AnnotationRef, AttributeDef, Element, SourceUnit};
use phero_syntax::rune::lexer::{lex, RuneToken};
use phero_syntax::Span;

use super::surface::{ReferenceContext, SurfaceIndex};
use crate::graph::ids;

/// Builds the span index for one `.rosetta` source over the parser's
/// recovered AST: a broken source indexes what parsed, one with no AST
/// yields an empty index, and this never panics.
pub fn rune_index(source: &str) -> SurfaceIndex {
    let mut index = SurfaceIndex::default();
    let Some(unit) = phero_syntax::rune::parse_rune(source).ast else {
        return index;
    };
    let tokens = Tokens(lex(source));
    Walk {
        index: &mut index,
        tokens: &tokens,
        unit: &unit,
    }
    .run();
    index
}

/// The sorted token table.
struct Tokens<'src>(Vec<(RuneToken<'src>, Span)>);

impl Tokens<'_> {
    /// The tokens inside `within`, in order.
    fn inside(&self, within: Span) -> impl Iterator<Item = &(RuneToken<'_>, Span)> {
        let first = self
            .0
            .partition_point(|(_, span)| span.start < within.start);
        self.0[first..]
            .iter()
            .take_while(move |(_, span)| span.end <= within.end)
    }

    /// The span of the first identifier spelled `name` inside `within`,
    /// after skipping `skip` leading tokens. An escaped identifier's span
    /// drops its `^`, so it slices to the written name.
    fn name(&self, within: Span, name: &str, skip: usize) -> Option<Span> {
        self.inside(within)
            .skip(skip)
            .find_map(|(token, span)| match token {
                RuneToken::Ident((text, escaped)) if *text == name => {
                    let start = span.start + usize::from(*escaped);
                    Some(Span::from(start..span.end))
                }
                _ => None,
            })
    }

    /// The span of the last segment of the dotted name that follows the
    /// `namespace` keyword inside `within`.
    fn namespace_name(&self, within: Span) -> Option<Span> {
        let tokens = self
            .inside(within)
            .skip_while(|(token, _)| *token != RuneToken::Ident(("namespace", false)))
            .skip(1);
        Self::dotted_tail(tokens)
    }

    /// The span of the last segment of the dotted name a reference node
    /// starts with: an attribute's type call (`a.b.T(args)` names `T`), a
    /// super type, or an annotation use (`[metadata scheme]` names
    /// `metadata`). This is the written name a rename replaces, so type
    /// arguments, qualifiers and brackets stay untouched.
    fn reference_name(&self, within: Span) -> Option<Span> {
        let tokens = self
            .inside(within)
            .skip_while(|(token, _)| matches!(token, RuneToken::Punct("[")));
        Self::dotted_tail(tokens)
    }

    /// The last identifier of the `Ident (. Ident)*` run at the start of
    /// `tokens`, without an escape's `^`.
    fn dotted_tail<'t>(
        mut tokens: impl Iterator<Item = &'t (RuneToken<'t>, Span)>,
    ) -> Option<Span> {
        let mut last = None;
        loop {
            match tokens.next() {
                Some((RuneToken::Ident((_, escaped)), span)) => {
                    last = Some(Span::from(span.start + usize::from(*escaped)..span.end));
                }
                _ => return last,
            }
            match tokens.next() {
                Some((RuneToken::Punct("."), _)) => {}
                _ => return last,
            }
        }
    }
}

struct Walk<'a> {
    index: &'a mut SurfaceIndex,
    tokens: &'a Tokens<'a>,
    unit: &'a SourceUnit,
}

impl Walk<'_> {
    fn run(&mut self) {
        let namespace = &self.unit.namespace;
        if let Some(span) = self.tokens.namespace_name(namespace.span) {
            self.index.push_definition(
                kinds::RUNE_NAMESPACE,
                namespace.name.0.clone(),
                span,
                namespace.span,
            );
        }
        for element in &self.unit.elements {
            self.element(element);
        }
    }

    fn element(&mut self, element: &Element) {
        let (model_kind, name) = match (model_kind(element), element.name()) {
            (Some(model_kind), Some(name)) => (model_kind, name),
            _ => return,
        };
        let Some(kind) = ids::rune_element_kind(model_kind) else {
            return;
        };
        let qualified = ids::rune_name(&self.unit.namespace.name.0, &[name]);
        // The element keyword(s) come first; `library function` is two.
        let skip = if matches!(element, Element::LibraryFunction(_)) {
            2
        } else {
            1
        };
        if let Some(span) = self.tokens.name(element.span(), name, skip) {
            self.index
                .push_definition(kind, qualified.clone(), span, element.span());
        }

        match element {
            Element::Data(data) | Element::Choice(data) => {
                if let Some(super_type) = &data.super_type {
                    self.reference(
                        &[kinds::RUNE_TYPE],
                        super_type.name.0.clone(),
                        super_type.span,
                        ReferenceContext::RuneExtends,
                    );
                }
                self.annotations(&data.annotations);
                let choice = matches!(element, Element::Choice(_));
                for attribute in &data.attributes {
                    self.attribute(&qualified, attribute, choice);
                }
            }
            Element::Annotation(annotation) => {
                for attribute in &annotation.attributes {
                    self.attribute(&qualified, attribute, false);
                }
            }
            Element::Enumeration(enumeration) => {
                if let Some(super_type) = &enumeration.super_type {
                    self.reference(
                        &[kinds::RUNE_ENUM],
                        super_type.name.0.clone(),
                        super_type.span,
                        ReferenceContext::RuneExtends,
                    );
                }
                self.annotations(&enumeration.annotations);
                for value in &enumeration.values {
                    if let Some(span) = self.tokens.name(value.span, &value.name, 0) {
                        self.index.push_definition(
                            kinds::RUNE_ENUM_VALUE,
                            ids::qualify(&[&qualified, &value.name]),
                            span,
                            value.span,
                        );
                    }
                    self.annotations(&value.annotations);
                }
            }
            Element::TypeAlias(alias) => {
                self.type_call(&alias.type_call.name.0, alias.type_call.span);
                self.annotations(&alias.annotations);
            }
            Element::Function(function) => {
                self.annotations(&function.annotations);
                for attribute in function.inputs.iter().chain(&function.output) {
                    self.type_call(&attribute.type_call.name.0, attribute.type_call.span);
                    self.annotations(&attribute.annotations);
                }
            }
            Element::LibraryFunction(function) => {
                for (_, type_call, _) in &function.parameters {
                    self.type_call(&type_call.name.0, type_call.span);
                }
                let output = &function.return_type;
                self.type_call(&output.name.0, output.span);
            }
            Element::Rule(rule) => {
                if let Some(input) = &rule.input {
                    self.type_call(&input.name.0, input.span);
                }
            }
            _ => {}
        }
    }

    /// One attribute of a type, choice or annotation: a definition, its
    /// type call and its annotations. A choice option is named by its type,
    /// so its name is the type call's last segment.
    fn attribute(&mut self, owner: &str, attribute: &AttributeDef, choice: bool) {
        let within = if choice {
            attribute.type_call.span
        } else {
            attribute.span
        };
        let name_span = if choice {
            self.tokens
                .inside(within)
                .filter_map(|(token, span)| match token {
                    RuneToken::Ident((text, escaped)) if *text == attribute.name => {
                        Some(Span::from(span.start + usize::from(*escaped)..span.end))
                    }
                    _ => None,
                })
                .last()
        } else {
            self.tokens
                .name(within, &attribute.name, usize::from(attribute.is_override))
        };
        if let Some(span) = name_span {
            self.index.push_definition(
                kinds::RUNE_ATTRIBUTE,
                ids::qualify(&[owner, &attribute.name]),
                span,
                attribute.span,
            );
        }
        self.type_call(&attribute.type_call.name.0, attribute.type_call.span);
        self.annotations(&attribute.annotations);
    }

    fn type_call(&mut self, name: &str, span: Span) {
        self.reference(
            &[kinds::RUNE_TYPE, kinds::RUNE_ENUM],
            name.to_string(),
            span,
            ReferenceContext::RuneAttributeType,
        );
    }

    fn annotations(&mut self, annotations: &[AnnotationRef]) {
        for annotation in annotations {
            self.reference(
                &[kinds::RUNE_ANNOTATION],
                annotation.annotation.0.clone(),
                annotation.span,
                ReferenceContext::RuneAnnotation,
            );
        }
    }

    /// Records a reference whose node spans `within`; the reference span is
    /// the written name's last segment ([`Tokens::reference_name`]). A node
    /// with no recoverable name records nothing.
    fn reference(
        &mut self,
        target_kinds: &'static [&'static str],
        name: String,
        within: Span,
        context: ReferenceContext,
    ) {
        if let Some(span) = self.tokens.reference_name(within) {
            self.index.push_reference(target_kinds, name, span, context);
        }
    }
}

/// The wire tag of an element (`phero_ir::rune::RuneElement::tag`), the
/// key of [`ids::rune_element_kind`].
fn model_kind(element: &Element) -> Option<&'static str> {
    Some(match element {
        Element::Data(_) => "data",
        Element::Choice(_) => "choice",
        Element::Enumeration(_) => "enumeration",
        Element::Annotation(_) => "annotation",
        Element::TypeAlias(_) => "typeAlias",
        Element::BasicType(_) => "basicType",
        Element::RecordType(_) => "recordType",
        Element::LibraryFunction(_) => "libraryFunction",
        Element::Function(_) => "function",
        Element::Rule(_) => "rule",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "namespace a.b\n\ntype Base:\n    x int (1..1)\n\ntype T extends Base:\n    override x int (1..1)\n    e E (0..1) [metadata scheme]\n\nchoice C:\n    T\n    Base\n\nenum E:\n    ONE\n    ^TWO\n\nlibrary function f(x number) number\n";

    fn names(index: &SurfaceIndex) -> Vec<(String, String, String)> {
        index
            .definitions
            .iter()
            .map(|definition| {
                (
                    definition.kind.clone(),
                    definition.name.clone(),
                    SOURCE[definition.name_span.start..definition.name_span.end].to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn definitions_are_qualified_and_spanned_on_the_written_name() {
        let index = rune_index(SOURCE);
        let names = names(&index);
        let expect = |kind: &str, name: &str, written: &str| {
            assert!(
                names.contains(&(kind.into(), name.into(), written.into())),
                "missing {kind} {name}: {names:?}"
            );
        };
        expect(kinds::RUNE_NAMESPACE, "a.b", "b");
        expect(kinds::RUNE_TYPE, "a.b.Base", "Base");
        expect(kinds::RUNE_TYPE, "a.b.T", "T");
        expect(kinds::RUNE_ATTRIBUTE, "a.b.T.x", "x");
        expect(kinds::RUNE_ATTRIBUTE, "a.b.C.T", "T");
        expect(kinds::RUNE_ATTRIBUTE, "a.b.C.Base", "Base");
        expect(kinds::RUNE_ENUM, "a.b.E", "E");
        expect(kinds::RUNE_ENUM_VALUE, "a.b.E.TWO", "TWO");
        expect(kinds::RUNE_FUNCTION, "a.b.f", "f");
        // `type T` is the definition; the option `T` is spanned in the
        // choice, not at the type's own name.
        let option = index
            .definitions
            .iter()
            .find(|definition| definition.name == "a.b.C.T")
            .unwrap();
        assert!(option.name_span.start > SOURCE.find("choice").unwrap());
    }

    #[test]
    fn references_carry_hints_only() {
        let index = rune_index(SOURCE);
        let contexts: Vec<_> = index
            .references
            .iter()
            .map(|reference| (reference.context, reference.name.as_str()))
            .collect();
        assert!(contexts.contains(&(ReferenceContext::RuneExtends, "Base")));
        assert!(contexts.contains(&(ReferenceContext::RuneAttributeType, "E")));
        assert!(contexts.contains(&(ReferenceContext::RuneAnnotation, "metadata")));
    }

    #[test]
    fn reference_spans_cover_the_written_name_only() {
        let source = "namespace a\n\ntype T:\n    n number(digits: 3) (1..1) [metadata scheme]\n    q a.T (0..1)\n";
        let index = rune_index(source);
        let written: Vec<(&str, &str)> = index
            .references
            .iter()
            .map(|reference| {
                (
                    reference.name.as_str(),
                    &source[reference.span.start..reference.span.end],
                )
            })
            .collect();
        assert!(written.contains(&("number", "number")), "{written:?}");
        assert!(written.contains(&("metadata", "metadata")), "{written:?}");
        assert!(written.contains(&("a.T", "T")), "{written:?}");
    }

    #[test]
    fn a_broken_source_indexes_what_parsed_and_never_panics() {
        let index = rune_index("namespace a\ntype Good:\n    x int (1..1)\ntype Broken\n");
        assert!(index
            .definitions
            .iter()
            .any(|definition| definition.name == "a.Good"));
        assert!(rune_index("").definitions.is_empty());
        assert!(rune_index("type ^").definitions.is_empty());
    }
}
