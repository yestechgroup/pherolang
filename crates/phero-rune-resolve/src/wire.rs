//! The resolved model → the versioned [`phero_ir::rune::RuneModel`] wire
//! root (RN19, pherolang#422).
//!
//! This replaces the hand-rendered `sigil-model/1` canonical JSON: every
//! fact that JSON carried is carried here, in the phero-ir conventions
//! (camelCase, adjacent tagging, empty = minimal), and the built-in library
//! is referenced instead of carried. `scripts/rune/oracle_compare.py`'s
//! `legacy_shape()` is the inverse used by the Java oracle comparison, so a
//! shape change here that drops a fact shows up as an oracle mismatch.

use phero_ir::rune as w;
use phero_rune_model as m;
use phero_rune_model::expr::{Expr, InlineFunction, SwitchGuard};

use crate::{ElementId, Resolution};

/// Renders a resolved model as its wire artifact.
///
/// `sources` maps file names to their text (user files; builtins may be
/// omitted): diagnostics are located against it. A diagnostic whose file
/// has no source text (or that carries no span) has no `span`.
pub fn to_wire(resolution: &Resolution, sources: &[(String, String)]) -> w::RuneModel {
    let mut model = w::RuneModel::new();
    let builtin_count = resolution.files.len() - resolution.user_files().len();
    model.builtins = resolution.files[..builtin_count]
        .iter()
        .map(|file| w::BuiltinFile {
            name: file.name.clone(),
            namespace: file.namespace.clone(),
            version: file.version.clone(),
        })
        .collect();
    model.files = resolution
        .user_files()
        .iter()
        .map(|file| file_wire(file, resolution))
        .collect();
    model.diagnostics = resolution
        .diagnostics
        .iter()
        .map(|d| w::RuneDiagnostic {
            severity: match d.severity {
                m::Severity::Error => w::RuneSeverity::Error,
                // The Rune wire format has two classes; Rune resolution
                // emits no hint, and one would publish as advice-level
                // warning rather than bump the artifact (pherolang#369).
                m::Severity::Warning | m::Severity::Hint => w::RuneSeverity::Warning,
            },
            code: d.code.to_string(),
            message: d.message.clone(),
            file: d.file.clone(),
            path: d.path.clone(),
            span: d.span.and_then(|span| {
                let text = &sources.iter().find(|(name, _)| *name == d.file)?.1;
                Some(w::SourceRange {
                    start: position(text, span.start),
                    end: position(text, span.end),
                })
            }),
        })
        .collect();
    model
}

fn position(text: &str, offset: usize) -> w::SourcePosition {
    let (line, column) = m::line_col_in(text, offset);
    w::SourcePosition {
        line: u32::try_from(line).unwrap_or(u32::MAX),
        column: u32::try_from(column).unwrap_or(u32::MAX),
    }
}

fn file_wire(file: &m::ModelFile, res: &Resolution) -> w::RuneFile {
    w::RuneFile {
        name: file.name.clone(),
        namespace: file.namespace.clone(),
        overridden: file.overridden,
        scope: file.scope.as_ref().map(|scope| w::RuneScope {
            name: scope.name.clone(),
            definition: scope.definition.clone(),
        }),
        version: file.version.clone(),
        imports: file
            .imports
            .iter()
            .map(|import| w::RuneImport {
                imported_namespace: import.imported_namespace.clone(),
                wildcard: import.wildcard,
                namespace_alias: import.namespace_alias.clone(),
            })
            .collect(),
        configurations: file
            .configurations
            .iter()
            .map(|configuration| w::Configuration {
                q_type: match configuration.q_type {
                    m::QualifiableType::Event => w::QualifiableType::Event,
                    m::QualifiableType::Product => w::QualifiableType::Product,
                },
                root: type_ref(&configuration.root, res),
            })
            .collect(),
        elements: file
            .elements
            .iter()
            .map(|element| element_wire(element, res))
            .collect(),
    }
}

fn qname(res: &Resolution, id: usize) -> String {
    res.element_names[id].clone()
}

fn type_ref(type_ref: &m::TypeRef, res: &Resolution) -> w::RuneTypeRef {
    w::RuneTypeRef {
        name: type_ref.name.clone(),
        arguments: type_arguments(&type_ref.arguments),
        resolved: type_ref.resolved.map(|id| qname(res, id)),
    }
}

fn type_arguments(arguments: &[m::TypeCallArgument]) -> Vec<w::TypeArgument> {
    arguments
        .iter()
        .map(|argument| w::TypeArgument {
            parameter: argument.parameter.clone(),
            value: match &argument.argument_value {
                m::ArgumentValue::Reference(r) => w::ArgumentValue::Reference(r.clone()),
                m::ArgumentValue::Int(i) => w::ArgumentValue::Int(*i),
                m::ArgumentValue::Number(n) => w::ArgumentValue::Number(n.clone()),
                m::ArgumentValue::Str(s) => w::ArgumentValue::String(s.clone()),
                m::ArgumentValue::Bool(b) => w::ArgumentValue::Boolean(*b),
            },
        })
        .collect()
}

fn annotations(annotations: &[m::AnnotationRef], res: &Resolution) -> Vec<w::AnnotationRef> {
    annotations
        .iter()
        .map(|a| w::AnnotationRef {
            annotation: w::NamedTarget {
                name: a.annotation.clone(),
                resolved: a.annotation_resolved.map(|id| qname(res, id)),
            },
            attribute: a.attribute.clone(),
            qualifiers: a
                .qualifiers
                .iter()
                .map(|q| w::AnnotationQualifier {
                    name: q.name.clone(),
                    value: match &q.qualifier_value {
                        m::QualifierValue::Str(s) => w::QualifierValue::String(s.clone()),
                        m::QualifierValue::Path { data, attributes } => {
                            w::QualifierValue::Path(w::QualifierPath {
                                data: data.clone(),
                                attributes: attributes.clone(),
                            })
                        }
                    },
                })
                .collect(),
        })
        .collect()
}

fn doc_references(references: &[m::DocReference]) -> Vec<w::DocReference> {
    references
        .iter()
        .map(|d| w::DocReference {
            for_path: d.for_path.clone(),
            body: d.body.clone(),
            corpora: d.corpora.clone(),
            segments: d
                .segments
                .iter()
                .map(|(segment, reference)| w::DocSegment {
                    segment: segment.clone(),
                    reference: reference.clone(),
                })
                .collect(),
            rationales: d
                .rationales
                .iter()
                .map(|r| w::Rationale {
                    rationale: r.rationale.clone(),
                    rationale_author: r.rationale_author.clone(),
                })
                .collect(),
            structured_provision: d.structured_provision.clone(),
            provision: d.provision.clone(),
            reported_field: d.reported_field,
        })
        .collect()
}

fn rule_references(rules: &[m::RuleReference], res: &Resolution) -> Vec<w::RuleReference> {
    rules
        .iter()
        .map(|r| w::RuleReference {
            rule: r.resolved.map(|id| qname(res, id)).or(r.rule.clone()),
            empty: r.empty,
        })
        .collect()
}

fn cardinality(cardinality: &m::Cardinality) -> w::Cardinality {
    w::Cardinality {
        min: cardinality.min,
        max: match cardinality.max {
            m::CardinalityMax::Finite(max) => Some(max),
            m::CardinalityMax::Unbounded => None,
        },
    }
}

fn attribute(a: &m::Attribute, res: &Resolution) -> w::Attribute {
    w::Attribute {
        name: a.name.clone(),
        r#override: a.is_override,
        r#type: type_ref(&a.type_ref, res),
        cardinality: cardinality(&a.cardinality),
        definition: a.definition.clone(),
        annotations: annotations(&a.annotations, res),
        labels: a.labels.iter().map(|l| l.label.clone()).collect(),
        rule_references: rule_references(&a.rule_references, res),
        doc_references: doc_references(&a.doc_references),
    }
}

fn attributes(attributes: &[m::Attribute], res: &Resolution) -> Vec<w::Attribute> {
    attributes.iter().map(|a| attribute(a, res)).collect()
}

fn conditions(conditions: &[m::Condition], res: &Resolution) -> Vec<w::Condition> {
    conditions
        .iter()
        .map(|c| w::Condition {
            name: c.name.clone(),
            definition: c.definition.clone(),
            annotations: annotations(&c.annotations, res),
            doc_references: doc_references(&c.doc_references),
            expression: expr(&c.expression),
        })
        .collect()
}

fn parameters(parameters: &[m::TypeParameter], res: &Resolution) -> Vec<w::TypeParameter> {
    parameters
        .iter()
        .map(|p| w::TypeParameter {
            name: p.name.clone(),
            r#type: type_ref(&p.type_ref, res),
            definition: p.definition.clone(),
        })
        .collect()
}

/// A by-name reference renders as the resolved FQN, falling back to the
/// written name when unresolved (matching the oracle dumper, which emits
/// FQNs of resolved targets).
fn named_ref(reference: &m::NamedRef, res: &Resolution) -> String {
    match reference.resolved {
        Some(id) => qname(res, id),
        None => reference.name.clone(),
    }
}

/// A transform annotation's reference renders as the resolved target's
/// qualified name — the schema element's FQN, or the SerializationFormat
/// literal as `<enum FQN>.<VALUE>` — falling back to the written name.
fn transform_reference(transform: &m::TransformAnnotation, res: &Resolution) -> Option<String> {
    match &transform.reference_resolved {
        Some(m::TransformRefTarget::Schema(id)) => Some(qname(res, *id)),
        Some(m::TransformRefTarget::Format(enum_id, value)) => {
            Some(format!("{}.{}", res.qname(ElementId(*enum_id)), value))
        }
        None => transform.reference.clone(),
    }
}

/// The Ecore model's derived condition of a condition-less choice
/// (`Choice.getConditions()` returns a hardcoded `one-of item`).
fn choice_condition() -> w::Condition {
    w::Condition {
        name: Some("Choice".to_string()),
        definition: None,
        annotations: Vec::new(),
        doc_references: Vec::new(),
        expression: w::RuneExpr::OneOf(Box::new(w::RuneExpr::ImplicitVariable)),
    }
}

fn element_wire(element: &m::SemanticElement, res: &Resolution) -> w::RuneElement {
    use m::SemanticElement as S;
    match element {
        S::Data(d) => {
            let mut data_conditions = conditions(&d.conditions, res);
            if d.is_choice && data_conditions.is_empty() {
                data_conditions.push(choice_condition());
            }
            let data = w::Data {
                name: d.name.clone(),
                definition: d.definition.clone(),
                super_type: d.super_type.as_ref().map(|t| type_ref(t, res)),
                annotations: annotations(&d.annotations, res),
                doc_references: doc_references(&d.doc_references),
                attributes: attributes(&d.attributes, res),
                conditions: data_conditions,
            };
            if d.is_choice {
                w::RuneElement::Choice(data)
            } else {
                w::RuneElement::Data(data)
            }
        }
        S::Enumeration(e) => w::RuneElement::Enumeration(w::Enumeration {
            name: e.name.clone(),
            definition: e.definition.clone(),
            super_type: e.super_type.as_ref().map(|t| type_ref(t, res)),
            annotations: annotations(&e.annotations, res),
            doc_references: doc_references(&e.doc_references),
            values: e
                .values
                .iter()
                .map(|v| w::EnumValue {
                    name: v.name.clone(),
                    display: v.display.clone(),
                    definition: v.definition.clone(),
                    annotations: annotations(&v.annotations, res),
                    doc_references: doc_references(&v.doc_references),
                })
                .collect(),
        }),
        S::Annotation(a) => w::RuneElement::Annotation(w::Annotation {
            name: a.name.clone(),
            definition: a.definition.clone(),
            prefix: a.prefix.clone(),
            attributes: attributes(&a.attributes, res),
        }),
        S::TypeAlias(t) => w::RuneElement::TypeAlias(w::TypeAlias {
            name: t.name.clone(),
            definition: t.definition.clone(),
            parameters: parameters(&t.parameters, res),
            r#type: type_ref(&t.type_ref, res),
            annotations: annotations(&t.annotations, res),
            conditions: conditions(&t.conditions, res),
        }),
        S::BasicType(b) => w::RuneElement::BasicType(w::BasicType {
            name: b.name.clone(),
            definition: b.definition.clone(),
            parameters: parameters(&b.parameters, res),
        }),
        S::RecordType(r) => w::RuneElement::RecordType(w::RecordType {
            name: r.name.clone(),
            definition: r.definition.clone(),
            features: r
                .features
                .iter()
                .map(|f| w::RecordFeature {
                    name: f.name.clone(),
                    r#type: type_ref(&f.type_ref, res),
                })
                .collect(),
        }),
        S::LibraryFunction(f) => w::RuneElement::LibraryFunction(w::LibraryFunction {
            name: f.name.clone(),
            definition: f.definition.clone(),
            parameters: f
                .parameters
                .iter()
                .map(|p| w::LibraryParameter {
                    name: p.name.clone(),
                    r#type: type_ref(&p.type_ref, res),
                    is_array: p.is_array,
                })
                .collect(),
            return_type: type_ref(&f.return_type, res),
        }),
        S::Function(f) => w::RuneElement::Function(w::Function {
            name: f.name.clone(),
            definition: f.definition.clone(),
            super_function: f.super_function.as_ref().map(|t| type_ref(t, res)),
            transform: f
                .transform
                .iter()
                .map(|t| w::Transform {
                    kind: t.kind.as_str().to_string(),
                    reference: transform_reference(t, res),
                })
                .collect(),
            dispatch: f.dispatch.as_ref().map(|d| w::Dispatch {
                attribute: d.attribute.clone(),
                enumeration: d.enumeration.clone(),
                value: d.value.clone(),
            }),
            annotations: annotations(&f.annotations, res),
            doc_references: doc_references(&f.doc_references),
            inputs: attributes(&f.inputs, res),
            output: f.output.as_ref().map(|o| attribute(o, res)),
            shortcuts: f
                .shortcuts
                .iter()
                .map(|s| w::Shortcut {
                    name: s.name.clone(),
                    definition: s.definition.clone(),
                    expression: expr(&s.expression),
                })
                .collect(),
            conditions: conditions(&f.conditions, res),
            operations: f
                .operations
                .iter()
                .map(|o| w::Operation {
                    definition: o.definition.clone(),
                    add: o.add,
                    assign_root: o.assign_root.clone(),
                    path: o.path.iter().map(|p| p.feature.clone()).collect(),
                    expression: expr(&o.expression),
                })
                .collect(),
            post_conditions: conditions(&f.post_conditions, res),
        }),
        S::Rule(r) => w::RuneElement::Rule(w::Rule {
            name: r.name.clone(),
            definition: r.definition.clone(),
            eligibility: r.eligibility,
            input: r.input.as_ref().map(|t| type_ref(t, res)),
            expression: expr(&r.expression),
        }),
        S::Report(r) => w::RuneElement::Report(w::Report {
            regulatory_body: w::RegulatoryBody {
                body: named_ref(&r.regulatory.body, res),
                corpora: r
                    .regulatory
                    .corpora
                    .iter()
                    .map(|c| named_ref(c, res))
                    .collect(),
                segments: r
                    .regulatory
                    .segments
                    .iter()
                    .map(|s| w::DocSegment {
                        segment: named_ref(&s.segment, res),
                        reference: s.reference.clone(),
                    })
                    .collect(),
            },
            eligibility_rules: r
                .eligibility_rules
                .iter()
                .map(|e| named_ref(e, res))
                .collect(),
            input_type: type_ref(&r.input_type, res),
            report_type: named_ref(&r.report_type, res),
            rule_source: r.rule_source.as_ref().map(|s| named_ref(s, res)),
        }),
        S::ExternalRuleSource(s) => w::RuneElement::ExternalRuleSource(w::ExternalRuleSource {
            name: s.name.clone(),
            super_source: s.super_source.as_ref().map(|t| type_ref(t, res)),
            external_classes: s
                .classes
                .iter()
                .map(|c| w::ExternalClass {
                    data: type_ref(&c.data, res),
                    attributes: c
                        .attributes
                        .iter()
                        .map(|a| w::ExternalAttribute {
                            operator: if a.add { "+" } else { "-" }.to_string(),
                            attribute: a.attribute.clone(),
                            rule_references: rule_references(&a.rule_references, res),
                        })
                        .collect(),
                })
                .collect(),
        }),
        S::Schema(s) => w::RuneElement::Schema(w::Schema {
            name: s.name.clone(),
            definition: s.definition.clone(),
            format: s.format.clone(),
            annotations: annotations(&s.annotations, res),
        }),
        S::Body(b) => w::RuneElement::Body(w::Body {
            name: b.name.clone(),
            body_type: b.body_type.clone(),
            definition: b.definition.clone(),
        }),
        S::Corpus(c) => w::RuneElement::Corpus(w::Corpus {
            name: c.name.clone(),
            corpus_type: c.corpus_type.clone(),
            display_name: c.display_name.clone(),
            body: c.body.clone(),
            definition: c.definition.clone(),
        }),
        S::Segment(s) => w::RuneElement::Segment(w::Segment {
            name: s.name.clone(),
        }),
        S::MetaType(t) => w::RuneElement::MetaType(w::MetaType {
            name: t.name.clone(),
            r#type: type_ref(&t.type_ref, res),
        }),
    }
}

fn boxed(e: &Expr) -> Box<w::RuneExpr> {
    Box::new(expr(e))
}

fn functional(argument: &Expr, function: Option<&InlineFunction>) -> w::Functional {
    w::Functional {
        argument: boxed(argument),
        function: function.map(|f| w::InlineFunction {
            parameters: f.parameters.clone(),
            body: boxed(&f.body),
        }),
    }
}

fn binary(op: &str, card_mod: Option<&str>, left: &Expr, right: &Expr) -> w::RuneExpr {
    w::RuneExpr::Binary(w::Binary {
        op: op.to_string(),
        card_mod: card_mod.map(str::to_string),
        left: boxed(left),
        right: boxed(right),
    })
}

/// Renders one expression in its wire shape (spans and resolution
/// bookkeeping dropped).
pub fn expr(e: &Expr) -> w::RuneExpr {
    use w::RuneExpr as W;
    match e {
        Expr::BooleanLiteral { value } => W::Boolean(*value),
        Expr::StringLiteral { value } => W::String(value.clone()),
        Expr::NumberLiteral { text } => W::Number(text.clone()),
        Expr::IntLiteral { text } => W::Int(text.clone()),
        Expr::ListLiteral { elements } => W::List(elements.iter().map(expr).collect()),
        Expr::SymbolReference {
            symbol,
            explicit_arguments,
            raw_args,
        } => W::SymbolReference(w::SymbolReference {
            symbol: symbol.clone(),
            explicit: *explicit_arguments,
            args: raw_args.iter().map(expr).collect(),
        }),
        Expr::ImplicitVariable => W::ImplicitVariable,
        Expr::FeatureCall { receiver, feature } => W::FeatureCall(w::FeatureCall {
            receiver: boxed(receiver),
            feature: feature.clone(),
        }),
        Expr::DeepFeatureCall { receiver, feature } => W::DeepFeatureCall(w::FeatureCall {
            receiver: boxed(receiver),
            feature: feature.clone(),
        }),
        Expr::ArithmeticOperation {
            operator,
            left,
            right,
        } => binary(operator.as_str(), None, left, right),
        Expr::LogicalOperation {
            operator,
            left,
            right,
        } => binary(operator.as_str(), None, left, right),
        Expr::EqualityOperation {
            operator,
            card_mod,
            left,
            right,
        } => binary(operator.as_str(), Some(card_mod.as_str()), left, right),
        Expr::ComparisonOperation {
            operator,
            card_mod,
            left,
            right,
        } => binary(operator.as_str(), Some(card_mod.as_str()), left, right),
        Expr::ContainsExpression { left, right } => binary("contains", None, left, right),
        Expr::DisjointExpression { left, right } => binary("disjoint", None, left, right),
        Expr::DefaultOperation { left, right } => binary("default", None, left, right),
        Expr::JoinOperation {
            left,
            right,
            explicit_separator,
        } => W::Join(w::Join {
            left: boxed(left),
            right: boxed(right),
            explicit_separator: *explicit_separator,
        }),
        Expr::ConditionalExpression {
            if_,
            ifthen,
            elsethen,
            full,
        } => W::Conditional(w::Conditional {
            r#if: boxed(if_),
            then: boxed(ifthen),
            r#else: boxed(elsethen),
            full: *full,
        }),
        Expr::OnlyExistsExpression {
            args,
            has_parentheses,
        } => W::OnlyExists(w::OnlyExists {
            args: args.iter().map(expr).collect(),
            parentheses: *has_parentheses,
        }),
        Expr::ExistsExpression { modifier, argument } => W::Exists(w::Exists {
            modifier: modifier.as_str().to_string(),
            argument: boxed(argument),
        }),
        Expr::AbsentExpression { argument } => W::Absent(boxed(argument)),
        Expr::OnlyElement { argument } => W::OnlyElement(boxed(argument)),
        Expr::CountOperation { argument } => W::Count(boxed(argument)),
        Expr::FlattenOperation { argument } => W::Flatten(boxed(argument)),
        Expr::DistinctOperation { argument } => W::Distinct(boxed(argument)),
        Expr::ReverseOperation { argument } => W::Reverse(boxed(argument)),
        Expr::FirstOperation { argument } => W::First(boxed(argument)),
        Expr::LastOperation { argument } => W::Last(boxed(argument)),
        Expr::SumOperation { argument } => W::Sum(boxed(argument)),
        Expr::AsKeyOperation { argument } => W::AsKey(boxed(argument)),
        Expr::OneOfOperation { argument } => W::OneOf(boxed(argument)),
        Expr::ChoiceOperation {
            necessity,
            attributes,
            argument,
        } => W::Choice(w::Choice {
            necessity: necessity.as_str().to_string(),
            attributes: attributes.clone(),
            argument: boxed(argument),
        }),
        Expr::ToStringOperation { argument } => W::ToString(boxed(argument)),
        Expr::ToNumberOperation { argument } => W::ToNumber(boxed(argument)),
        Expr::ToIntOperation { argument } => W::ToInt(boxed(argument)),
        Expr::ToTimeOperation { argument } => W::ToTime(boxed(argument)),
        Expr::ToEnumOperation {
            enumeration,
            argument,
        } => W::ToEnum(w::ToEnum {
            enumeration: enumeration.clone(),
            argument: boxed(argument),
        }),
        Expr::ToDateOperation { argument } => W::ToDate(boxed(argument)),
        Expr::ToDateTimeOperation { argument } => W::ToDateTime(boxed(argument)),
        Expr::ToZonedDateTimeOperation { argument } => W::ToZonedDateTime(boxed(argument)),
        Expr::SwitchOperation { argument, cases } => W::Switch(w::Switch {
            argument: boxed(argument),
            cases: cases
                .iter()
                .map(|case| w::SwitchCase {
                    guard: case.guard.as_ref().map(|guard| match guard {
                        SwitchGuard::Literal(literal) => w::SwitchGuard::Literal(boxed(literal)),
                        SwitchGuard::Reference(name) => w::SwitchGuard::Reference(name.clone()),
                    }),
                    expression: expr(&case.expression),
                })
                .collect(),
        }),
        Expr::WithMetaOperation { argument, entries } => W::WithMeta(w::WithMeta {
            argument: boxed(argument),
            entries: entries
                .iter()
                .map(|entry| w::KeyValue {
                    key: entry.key.clone(),
                    value: expr(&entry.value),
                })
                .collect(),
        }),
        Expr::AsOperation { type_, argument } => W::As(w::As {
            r#type: type_.clone(),
            argument: boxed(argument),
        }),
        Expr::ThenOperation { argument, function } => {
            W::Then(functional(argument, function.as_ref()))
        }
        Expr::FilterOperation { argument, function } => {
            W::Filter(functional(argument, function.as_ref()))
        }
        Expr::MapOperation { argument, function } => {
            W::Map(functional(argument, function.as_ref()))
        }
        Expr::ReduceOperation { argument, function } => {
            W::Reduce(functional(argument, function.as_ref()))
        }
        Expr::SortOperation { argument, function } => {
            W::Sort(functional(argument, function.as_ref()))
        }
        Expr::MinOperation { argument, function } => {
            W::Min(functional(argument, function.as_ref()))
        }
        Expr::MaxOperation { argument, function } => {
            W::Max(functional(argument, function.as_ref()))
        }
        Expr::ConstructorExpression {
            type_call,
            values,
            implicit_empty,
        } => W::Constructor(w::Constructor {
            r#type: w::ConstructorType {
                name: type_call.name.clone(),
                arguments: type_arguments(&type_call.arguments),
            },
            values: values
                .iter()
                .map(|pair| w::KeyValue {
                    key: pair.key.clone(),
                    value: expr(&pair.value),
                })
                .collect(),
            implicit_empty: *implicit_empty,
        }),
    }
}
