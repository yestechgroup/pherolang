//! The per-call clauses of an `invokes` entry (pherolang#512): the
//! `{ <output> as <feature>, <input> <- <feature> }` mapping block, the
//! `refuse when (<expr>)` clause, and the `effective <field>` per-record
//! model selection.
//!
//! Two phases, mirroring the decision links themselves:
//!
//! - **Lowering** ([`lower_invocations`]) runs with the operation, once its
//!   own record class is known: it lowers the authored clauses into the
//!   operation's `decisionRefs` (the post-pass in `ddd::links` keeps them and
//!   fills the resolved members), and checks what needs only the domain —
//!   mapping targets are features of the record class (E0257) and the
//!   selector is one of its `date` features (E0259) — plus a name mapped
//!   twice (E0256).
//! - **Validation** ([`validate_invocations`]) runs after rule 17, against
//!   the provided `.dmn` bucket: mapped names exist on the resolved service
//!   (E0256), the refusal types as boolean over the decided outputs and the
//!   record (E0258; parse-only without decision models), and every version
//!   selected by date declares a distinct ISO `effective` date
//!   (E0260/E0261).

use std::collections::BTreeSet;

use phero_diagnostics::dmn::{
    E_DUPLICATE_EFFECTIVE_DATE, E_INVALID_EFFECTIVE_SELECTOR, E_INVALID_REFUSE_CONDITION,
    E_MISSING_EFFECTIVE_DATE, E_UNKNOWN_MAPPED_NAME, E_UNKNOWN_MAPPING_TARGET,
};
use phero_ir::ddd::{DecisionMapping, DecisionRef, EffectiveSelection, MappingDirection};
use phero_ir::dmn::{DecisionService, DmnModel, MetadataKind};
use phero_syntax::ast as dsl;

use super::services::{resolve_decision_service, DecisionResolution};
use crate::conditions::{
    check_condition as pipeline_check_condition, when_interior, ConditionSpanning,
    ConditionWording, LintWording, ParseErrorPolicy,
};
use crate::diagnostic::Diagnostic;

/// One `invokes` entry awaiting the provided `.dmn` models: the authored
/// entry, the operation context the messages embed, and the operation's
/// record class (when it has one).
pub(crate) struct Invocation<'a> {
    pub(crate) entry: &'a dsl::DddDecisionRef,
    pub(crate) context: String,
    pub(crate) own_record: Option<(String, String)>,
}

/// The scope [`lower_invocations`] checks against.
pub(crate) struct InvocationScope<'a> {
    /// The operation context ("operation 'x' of service 'Y'").
    pub(crate) context: &'a str,
    /// The operation's record class: the delegation target repository's
    /// designed class (or the transition pin), a body's receiver class, or
    /// the single domain class a declared operation returns.
    pub(crate) own_record: Option<&'a (String, String)>,
    /// The fully lowered union; `None` defers the domain checks.
    pub(crate) union: Option<&'a phero_ir::Model>,
    /// The design source the refusal spans slice.
    pub(crate) source: &'a str,
}

/// Lowers one operation's `invokes` entries into their authored
/// `decisionRefs` companions (name, mappings, refusal text, selector field —
/// the resolved members fill in the post-pass), queues each entry for
/// [`validate_invocations`], and runs the domain-only checks.
pub(crate) fn lower_invocations<'a>(
    entries: &'a [dsl::DddDecisionRef],
    scope: &InvocationScope<'_>,
    queue: &mut Vec<Invocation<'a>>,
    local: &mut Vec<Diagnostic>,
) -> Vec<DecisionRef> {
    let features = match (scope.union, scope.own_record) {
        (Some(union), Some((package, class))) => super::class_features(union, package, class),
        _ => None,
    };
    entries
        .iter()
        .map(|entry| {
            let service = last_segment(entry);
            let mut reference = DecisionRef::new(service);
            let mut seen: BTreeSet<(bool, &str)> = BTreeSet::new();
            for mapping in &entry.mappings {
                let input = mapping.direction == dsl::DddMappingDirection::Input;
                if !seen.insert((input, mapping.name.text.as_str())) {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_MAPPED_NAME} {} '{}' of decision service '{service}' \
                                 is mapped twice by {}",
                                direction_word(mapping.direction),
                                mapping.name.text,
                                scope.context
                            ),
                            Some(mapping.span),
                        )
                        .with_help("map each service input and output at most once"),
                    );
                }
                if let (Some(features), Some((_, class))) = (&features, scope.own_record) {
                    if !features
                        .iter()
                        .any(|feature| feature.name == mapping.feature.text)
                    {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "{E_UNKNOWN_MAPPING_TARGET} mapping target '{}' of decision \
                                     service '{service}' is not a feature of class '{class}' in \
                                     {}",
                                    mapping.feature.text, scope.context
                                ),
                                Some(mapping.feature.span),
                            )
                            .with_help(feature_help(features))
                            .with_suggestion(
                                &mapping.feature.text,
                                features.iter().map(|feature| &feature.name),
                            ),
                        );
                    }
                }
                reference.mappings.push(DecisionMapping::new(
                    match mapping.direction {
                        dsl::DddMappingDirection::Input => MappingDirection::Input,
                        dsl::DddMappingDirection::Output => MappingDirection::Output,
                    },
                    mapping.name.text.clone(),
                    mapping.feature.text.clone(),
                ));
            }
            if let Some(field) = &entry.effective {
                check_selector(field, service, scope, features.as_deref(), local);
                reference.effective = Some(EffectiveSelection {
                    field: field.text.clone(),
                    candidates: Vec::new(),
                });
            }
            reference.refuse_when = entry
                .refuse
                .map(|span| when_interior(scope.source, span).to_string());
            queue.push(Invocation {
                entry,
                context: scope.context.to_string(),
                own_record: scope.own_record.cloned(),
            });
            reference
        })
        .collect()
}

/// E0259: the selector must be a single-valued `date` feature of the
/// record class. Deferred when the union did not lower.
fn check_selector(
    field: &dsl::Name,
    service: &str,
    scope: &InvocationScope<'_>,
    features: Option<&[&phero_ir::Feature]>,
    local: &mut Vec<Diagnostic>,
) {
    if scope.union.is_none() {
        return;
    }
    let Some((_, class)) = scope.own_record else {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_INVALID_EFFECTIVE_SELECTOR} effective selector '{}' of decision service \
                     '{service}' in {} has no record class to read it from",
                    field.text, scope.context
                ),
                Some(field.span),
            )
            .with_help(
                "select by date on an operation with a record: a delegation to a repository, \
                 a body with a receiver, or a declared operation returning one domain class",
            ),
        );
        return;
    };
    let Some(features) = features else {
        return;
    };
    let is_date = features.iter().any(|feature| {
        feature.name == field.text
            && feature.type_ == phero_ir::TypeRef::Primitive(phero_ir::PrimitiveType::Date)
            && !feature.multiplicity.is_many()
    });
    if !is_date {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_INVALID_EFFECTIVE_SELECTOR} effective selector '{}' of decision service \
                     '{service}' in {} is not a date feature of class '{class}'",
                    field.text, scope.context
                ),
                Some(field.span),
            )
            .with_help({
                let dates: Vec<&str> = features
                    .iter()
                    .filter(|feature| {
                        feature.type_ == phero_ir::TypeRef::Primitive(phero_ir::PrimitiveType::Date)
                            && !feature.multiplicity.is_many()
                    })
                    .map(|feature| feature.name.as_str())
                    .collect();
                if dates.is_empty() {
                    format!("class '{class}' declares no single-valued `date` feature")
                } else {
                    format!("the date features of '{class}': {}", dates.join(", "))
                }
            }),
        );
    }
}

/// Validates every queued `invokes` entry against the provided decision
/// models (see the module docs). An empty bucket only parse-checks the
/// refusals — the plain compile's loosely coupled record.
pub(crate) fn validate_invocations(
    invocations: &[Invocation<'_>],
    decisions: &[(String, DmnModel)],
    source: &str,
    context: Option<&phero_expr::TypeContext>,
) -> Vec<Diagnostic> {
    let mut local = Vec::new();
    for invocation in invocations {
        let entry = invocation.entry;
        let service_name = last_segment(entry);
        let resolved = if decisions.is_empty() {
            None
        } else {
            match resolve_decision_service(service_name, entry.pin.as_ref(), decisions) {
                DecisionResolution::Resolved { model, service, .. } => Some((model, service)),
                // Rule 17 reported the reference itself.
                _ => None,
            }
        };
        if let Some((model, service)) = resolved {
            check_mapped_names(invocation, model, service, &mut local);
        }
        if let Some(span) = entry.refuse {
            check_refusal(invocation, span, resolved, source, context, &mut local);
        }
        if entry.effective.is_some() && !decisions.is_empty() {
            check_effective_dates(invocation, decisions, &mut local);
        }
    }
    local
}

/// E0256: every mapped name is an input (for `<-`) or an output (for `as`)
/// the resolved service declares.
fn check_mapped_names(
    invocation: &Invocation<'_>,
    model: &DmnModel,
    service: &DecisionService,
    local: &mut Vec<Diagnostic>,
) {
    let outputs = output_names(model, service);
    for mapping in &invocation.entry.mappings {
        let declared: Vec<&str> = match mapping.direction {
            dsl::DddMappingDirection::Input => service.inputs.iter().map(String::as_str).collect(),
            dsl::DddMappingDirection::Output => outputs.iter().map(|(name, _)| *name).collect(),
        };
        if declared.contains(&mapping.name.text.as_str()) {
            continue;
        }
        let word = direction_word(mapping.direction);
        let help = if declared.is_empty() {
            format!("decision service '{}' declares no {word}s", service.name)
        } else {
            format!(
                "decision service '{}' declares the {word}s: {}",
                service.name,
                declared.join(", ")
            )
        };
        local.push(
            Diagnostic::error(
                format!(
                    "{E_UNKNOWN_MAPPED_NAME} decision service '{}' declares no {word} '{}' \
                     mapped by {}",
                    service.name, mapping.name.text, invocation.context
                ),
                Some(mapping.name.span),
            )
            .with_help(help),
        );
    }
}

/// The service's mappable output names with their types: each output
/// decision's single unnamed output under the decision's name, else each of
/// its named outputs (a named output is also mappable by name).
fn output_names<'a>(
    model: &'a DmnModel,
    service: &'a DecisionService,
) -> Vec<(&'a str, &'a phero_ir::TypeRef)> {
    let mut names = Vec::new();
    for output in &service.outputs {
        let Some(decision) = model
            .decisions
            .iter()
            .find(|decision| decision.name == *output)
        else {
            continue;
        };
        match decision.outputs.as_slice() {
            [only] if only.name.is_empty() => names.push((output.as_str(), &only.type_ref)),
            outputs => {
                for named in outputs.iter().filter(|named| !named.name.is_empty()) {
                    names.push((named.name.as_str(), &named.type_ref));
                }
            }
        }
    }
    names
}

/// E0258: the refusal parses, and — when the service resolved and the
/// union lowered — types as boolean with the record class as implicit
/// `self` and the decided outputs bound by their service spelling
/// (shadowing same-named record features: the decided value is the one
/// the refusal reads).
fn check_refusal(
    invocation: &Invocation<'_>,
    span: phero_syntax::Span,
    resolved: Option<(&DmnModel, &DecisionService)>,
    source: &str,
    context: Option<&phero_expr::TypeContext>,
    local: &mut Vec<Diagnostic>,
) {
    let service_name = last_segment(invocation.entry);
    let prefix = format!(
        "invalid refuse condition on decision service \
         '{service_name}' in {}: ",
        invocation.context
    );
    let wording = ConditionWording {
        parse_errors: ParseErrorPolicy::Emit,
        invalid_code: E_INVALID_REFUSE_CONDITION,
        boolean_code: E_INVALID_REFUSE_CONDITION,
        parse_prefix: prefix.clone(),
        type_errors_raw: false,
        boolean_prefix: format!("{prefix}condition "),
        lint: LintWording::Prefixed(format!("{}: ", invocation.context)),
        parse_help: None,
        typed_help: None,
    };
    let checker = match (resolved, context) {
        (Some((model, service)), Some(context)) => {
            let mut checker = phero_expr::TypeChecker::new(context.clone());
            if let Some((package, class)) = &invocation.own_record {
                checker = checker.with_self(package, class);
            }
            for (name, type_ref) in output_names(model, service) {
                checker = checker.with_binding(name, phero_expr::Ty::from_type_ref(type_ref));
            }
            Some(checker)
        }
        _ => None,
    };
    pipeline_check_condition(
        when_interior(source, span),
        ConditionSpanning::RebasedCapped {
            inner_start: span.start + 1,
            cap: span.end,
        },
        wording,
        checker,
        None,
        local,
    );
}

/// One provided model version of a service: its bucket path, the model,
/// and the strict date reading of its `effective` metadata.
pub(crate) type EffectiveVersion<'a> = (&'a str, &'a DmnModel, Option<(u32, u32, u32)>);

/// The provided model versions declaring `service`, in bucket order, each
/// with its `effective` metadata and the strict date reading of it.
pub(crate) fn effective_versions<'a>(
    service: &str,
    decisions: &'a [(String, DmnModel)],
) -> Vec<EffectiveVersion<'a>> {
    decisions
        .iter()
        .filter(|(_, model)| {
            model
                .services
                .iter()
                .any(|candidate| candidate.name == service)
        })
        .map(|(path, model)| {
            let date = effective_metadata(model).and_then(phero_ir::version::iso_date);
            (path.as_str(), model, date)
        })
        .collect()
}

/// The model's declared `effective` metadata, when any.
pub(crate) fn effective_metadata(model: &DmnModel) -> Option<&str> {
    model
        .metadata
        .iter()
        .find(|metadata| metadata.kind == MetadataKind::Effective)
        .map(|metadata| metadata.value.as_str())
}

/// E0260/E0261: every version selected by date carries a distinct ISO
/// `effective` date.
fn check_effective_dates(
    invocation: &Invocation<'_>,
    decisions: &[(String, DmnModel)],
    local: &mut Vec<Diagnostic>,
) {
    let service = last_segment(invocation.entry);
    let Some(field) = &invocation.entry.effective else {
        return;
    };
    let versions = effective_versions(service, decisions);
    for (path, model, date) in &versions {
        if date.is_none() {
            let help = match effective_metadata(model) {
                Some(value) => {
                    format!("its `effective \"{value}\"` is not an ISO `YYYY-MM-DD` calendar date")
                }
                None => "add an `effective \"YYYY-MM-DD\"` metadata line to the model".to_string(),
            };
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_MISSING_EFFECTIVE_DATE} decision model '{path}' providing \
                         '{service}' declares no ISO `effective` date, selected by {}",
                        invocation.context
                    ),
                    Some(field.span),
                )
                .with_help(help),
            );
        }
    }
    let mut reported: BTreeSet<(u32, u32, u32)> = BTreeSet::new();
    for (index, (_, model, date)) in versions.iter().enumerate() {
        let Some(date) = date else { continue };
        let sharing: Vec<&str> = versions[index..]
            .iter()
            .filter(|(_, _, other)| other.as_ref() == Some(date))
            .map(|(path, _, _)| *path)
            .collect();
        if sharing.len() < 2 || !reported.insert(*date) {
            continue;
        }
        let value = effective_metadata(model).unwrap_or_default();
        local.push(
            Diagnostic::error(
                format!(
                    "{E_DUPLICATE_EFFECTIVE_DATE} decision service '{service}' has two versions \
                     effective \"{value}\", selected by {}: provided by {}",
                    invocation.context,
                    sharing
                        .iter()
                        .map(|path| format!("'{path}'"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(field.span),
            )
            .with_help("give each version a distinct `effective` date, or provide only one"),
        );
    }
}

/// The entry's service name as the artifact spells it (its last segment).
fn last_segment(entry: &dsl::DddDecisionRef) -> &str {
    entry
        .name
        .segments
        .last()
        .map(|segment| segment.text.as_str())
        .unwrap_or_default()
}

fn direction_word(direction: dsl::DddMappingDirection) -> &'static str {
    match direction {
        dsl::DddMappingDirection::Input => "input",
        dsl::DddMappingDirection::Output => "output",
    }
}

fn feature_help(features: &[&phero_ir::Feature]) -> String {
    let names: BTreeSet<String> = features
        .iter()
        .map(|feature| feature.name.clone())
        .collect();
    if names.is_empty() {
        return "the class declares no features".to_string();
    }
    format!(
        "the class declares: {}",
        names.into_iter().collect::<Vec<_>>().join(", ")
    )
}
