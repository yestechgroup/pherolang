//! Executable emissions (epic pherolang#381): the arm-scoped `on` binding
//! (EV2), the payload bindings typed against the provided `.evt` contract,
//! and the fixed save/outbox producer contract (EV3).
//!
//! Every `emits` entry lowers here into its [`EventRef`] companion — the
//! arm exactly as authored and the payload bindings resolved per field.
//! The `.evt` contract identity (`contract`) is filled by the Stage 8
//! post-pass (`ddd::links`), which keeps the arm and payload lowered here.
//!
//! Payload typing scope: the operation's declared parameters plus, when the
//! operation has an own record (a repository delegation's designed class,
//! or a body's `=>` receiver class), that record bound as `self` — the DD9
//! query scope. Bindings are exact: an event field is a required single
//! value, so its type must equal the expression's (no widening, no
//! `Option`/`List` coercion). An unbound field completes implicitly from a
//! same-name parameter (`expr = <param>`) or a same-name feature of the
//! own record (`expr = self.<feature>`); both is ambiguous (`E0414`),
//! neither is unbound (`E0413`). Without the event's contract (no `.evt`
//! bucket, or a name rule 23 already refused), explicit bindings are still
//! parsed and typed — never deferred — but field matching and implicit
//! completion are skipped.

use std::collections::BTreeSet;

use phero_diagnostics::ddd::{
    E_EMIT_ARM_MISMATCH, E_EMIT_ARM_WITHOUT_TRANSITION, E_EMIT_DUPLICATE,
    E_EMIT_NO_RUNTIME_SURFACE, E_EMIT_PAYLOAD_DUPLICATE, E_EMIT_PAYLOAD_TYPE,
    E_EMIT_PAYLOAD_UNBOUND, E_EMIT_PAYLOAD_UNKNOWN_FIELD,
};
use phero_expr::Ty;
use phero_ir::ddd::{BindingSource, DddParam, EventRef, PayloadBinding, TransitionRef};
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;

use super::class_features;
use super::dtos::expr_ty;

/// What the payload typing of one operation's emissions may read.
pub(crate) struct EmissionScope<'a> {
    /// The combined design source the spans slice.
    pub(crate) source: &'a str,
    /// The operation label the messages embed (`operation 'x' of service
    /// 'Y'`).
    pub(crate) label: &'a str,
    /// The operation's declared parameters (empty for a delegation).
    pub(crate) params: &'a [DddParam],
    /// The own record bound as `self`, when the operation has one.
    pub(crate) own_record: Option<&'a (String, String)>,
    /// The imported domain union, for the implicit feature lookup.
    pub(crate) union: Option<&'a phero_ir::Model>,
    /// The typing context; `None` when a domain failed to lower (its own
    /// diagnostics already block the artifact).
    pub(crate) context: Option<&'a phero_expr::TypeContext>,
    /// The provided `.evt` contracts (empty: no bucket).
    pub(crate) events: &'a [(String, phero_ir::events::EventModel)],
}

/// Lowers one service operation's `emits` entries into their companions
/// and runs the EV2 arm checks, the duplicate check, the protected-surface
/// warning, and the payload rules. `transition` is the operation's
/// `transition` clause as written, and `resolved` whether
/// `lower_transition` accepted it (an unresolved binding already errored,
/// so the arm check stays silent — no cascade).
pub(crate) fn lower_emissions(
    op: &dsl::DddServiceOp,
    transition: Option<&dsl::DddTransitionRef>,
    resolved: bool,
    scope: &EmissionScope<'_>,
    local: &mut Vec<Diagnostic>,
) -> Vec<EventRef> {
    let label = scope.label;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for emit in &op.emits {
        if !seen.insert(emit.event.text.as_str()) {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_EMIT_DUPLICATE} {label} emits '{}' twice",
                        emit.event.text
                    ),
                    Some(emit.event.span),
                )
                .with_help("merge the entries into one"),
            );
        }
    }
    if op.is_protected {
        if let Some(first) = op.emits.first() {
            let names: Vec<&str> = op.emits.iter().map(|e| e.event.text.as_str()).collect();
            local.push(
                Diagnostic::warning(
                    format!(
                        "{E_EMIT_NO_RUNTIME_SURFACE} protected {label} emits '{}', but has no \
                         runtime surface",
                        names.join("', '")
                    ),
                    Some(first.event.span),
                )
                .with_help(
                    "move the emission to the exposed operation that performs the save, or \
                     drop `protected`",
                ),
            );
        }
    }
    op.emits
        .iter()
        .map(|emit| {
            let arm = emit.arm.as_ref().map(|arm| {
                check_arm(emit, arm, transition, resolved, label, local);
                TransitionRef::new(arm.trigger.text.clone())
                    .with_machine(arm.machine.as_ref().map(|machine| machine.text.clone()))
            });
            let payload = lower_payload(emit, scope, local);
            EventRef::new(emit.event.text.clone())
                .with_arm(arm)
                .with_payload(payload)
        })
        .collect()
}

/// The EV2 arm rule: `on` names the trigger the operation's `transition`
/// clause binds (E0409 without one, E0410 on a different trigger or
/// qualifier; an unqualified `on` is accepted against a qualified binding,
/// whose qualifier already fixes the machine).
fn check_arm(
    emit: &dsl::DddEmit,
    arm: &dsl::DddTransitionRef,
    transition: Option<&dsl::DddTransitionRef>,
    resolved: bool,
    label: &str,
    local: &mut Vec<Diagnostic>,
) {
    let spelling = |binding: &dsl::DddTransitionRef| match &binding.machine {
        Some(machine) => format!("{}.{}", machine.text, binding.trigger.text),
        None => binding.trigger.text.clone(),
    };
    let Some(binding) = transition else {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_EMIT_ARM_WITHOUT_TRANSITION} emission '{}' on {label} is scoped to arm \
                     '{}', but the operation binds no transition",
                    emit.event.text,
                    spelling(arm)
                ),
                Some(arm.span),
            )
            .with_help(
                "bind the transition with `=> <Repository>.save transition <Trigger>`, or drop \
                 `on` so the event fires on every committed save",
            ),
        );
        return;
    };
    if !resolved {
        return;
    }
    let trigger_differs = arm.trigger.text != binding.trigger.text;
    let qualifier_differs = matches!(
        (&arm.machine, &binding.machine),
        (Some(a), Some(b)) if a.text != b.text
    );
    if trigger_differs || qualifier_differs {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_EMIT_ARM_MISMATCH} emission '{}' on {label} is scoped to arm '{}', but \
                     the operation fires '{}'",
                    emit.event.text,
                    spelling(arm),
                    spelling(binding)
                ),
                Some(arm.span),
            )
            .with_help(format!(
                "write `on {}`, or move the emission to the operation that fires '{}'",
                spelling(binding),
                spelling(arm)
            )),
        );
    }
}

/// The event declaration `name` resolves to in the provided contracts
/// (first model in bucket order — rule 23's precedence).
fn resolve_event<'a>(
    name: &str,
    events: &'a [(String, phero_ir::events::EventModel)],
) -> Option<&'a phero_ir::events::EventDef> {
    events
        .iter()
        .find_map(|(_, model)| model.events.iter().find(|event| event.name == name))
}

/// Types one binding expression in the operation scope. Returns the type,
/// or `None` after pushing the errors (or when no typing context exists).
fn type_binding(
    text: &str,
    origin: Option<usize>,
    field: &str,
    event: &str,
    span: phero_syntax::Span,
    scope: &EmissionScope<'_>,
    local: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let label = scope.label;
    let cap = scope.source.len();
    // An explicit binding's errors land inside its expression; an implicit
    // one has no source text, so its errors land on the entry's event name.
    let rebase = |relative: phero_expr::ast::Span| -> phero_syntax::Span {
        let Some(origin) = origin else {
            return span;
        };
        let start = (origin + relative.start).min(cap);
        let end = (origin + relative.end).min(cap).max(start);
        (start..end).into()
    };
    let parsed = phero_expr::parse(text);
    let mut ok = true;
    for error in &parsed.errors {
        local.push(Diagnostic::error(
            format!(
                "{E_EMIT_PAYLOAD_TYPE} payload field '{field}' of emission '{event}' on {label}: \
                 {}",
                error.message
            ),
            Some(rebase(error.span)),
        ));
        ok = false;
    }
    let ast = parsed.ast?;
    if !ok {
        return None;
    }
    let context = scope.context?;
    let mut checker = phero_expr::TypeChecker::new(context.clone());
    if let Some((package, class)) = scope.own_record {
        checker = checker
            .with_self(package, class)
            .with_binding("self", Ty::class(package, class));
    }
    for param in scope.params {
        let mut ty = expr_ty(&param.type_);
        if param.multiplicity.as_ref().is_some_and(|m| m.is_many()) {
            ty = ty.list();
        }
        checker = checker.with_binding(param.name.clone(), ty);
    }
    match checker.type_of(&ast) {
        Ok(ty) => Some(ty),
        Err(errors) => {
            for error in errors {
                local.push(Diagnostic::error(
                    format!(
                        "{E_EMIT_PAYLOAD_TYPE} payload field '{field}' of emission '{event}' on \
                         {label}: {}",
                        error.message
                    ),
                    Some(rebase(error.span)),
                ));
            }
            None
        }
    }
}

/// Lowers one entry's payload: explicit bindings typed and matched against
/// the event's fields, then the implicit completions, in the event's field
/// order (explicit order when the contract is unavailable).
fn lower_payload(
    emit: &dsl::DddEmit,
    scope: &EmissionScope<'_>,
    local: &mut Vec<Diagnostic>,
) -> Vec<PayloadBinding> {
    let event_name = emit.event.text.as_str();
    let label = scope.label;
    let event = resolve_event(event_name, scope.events);
    let mut explicit: Vec<PayloadBinding> = Vec::new();
    let mut bound: BTreeSet<&str> = BTreeSet::new();
    for binding in &emit.payload {
        let field_name = binding.field.text.as_str();
        if !bound.insert(field_name) {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_EMIT_PAYLOAD_DUPLICATE} payload of emission '{event_name}' on \
                         {label} binds field '{field_name}' twice"
                    ),
                    Some(binding.field.span),
                )
                .with_help("remove the duplicate binding"),
            );
            continue;
        }
        let expected = match event {
            Some(event) => match event.fields.iter().find(|field| field.name == field_name) {
                Some(field) => Some(Ty::from_type_ref(&field.ty)),
                None => {
                    let declared: BTreeSet<String> = event
                        .fields
                        .iter()
                        .map(|field| field.name.clone())
                        .collect();
                    let help = match phero_diagnostics::did_you_mean_adaptive(field_name, &declared)
                    {
                        Some(suggestion) => format!("did you mean '{suggestion}'?"),
                        None if declared.is_empty() => {
                            format!("event '{event_name}' declares no fields")
                        }
                        None => format!(
                            "event '{event_name}' declares: {}",
                            declared.iter().cloned().collect::<Vec<_>>().join(", ")
                        ),
                    };
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_EMIT_PAYLOAD_UNKNOWN_FIELD} payload of emission \
                                 '{event_name}' on {label} binds unknown field '{field_name}'"
                            ),
                            Some(binding.field.span),
                        )
                        .with_help(help),
                    );
                    None
                }
            },
            None => None,
        };
        let text = &scope.source[binding.expr.start..binding.expr.end.min(scope.source.len())];
        let leading = text.len() - text.trim_start().len();
        let trimmed = text.trim();
        if let Some(found) = type_binding(
            trimmed,
            Some(binding.expr.start + leading),
            field_name,
            event_name,
            binding.expr,
            scope,
            local,
        ) {
            if let Some(expected) = &expected {
                if &found != expected {
                    local.push(Diagnostic::error(
                        format!(
                            "{E_EMIT_PAYLOAD_TYPE} payload field '{field_name}' of emission \
                             '{event_name}' on {label} expects {expected}, found {found}"
                        ),
                        Some(binding.expr),
                    ));
                }
            }
        }
        explicit.push(PayloadBinding::new(
            field_name,
            trimmed,
            BindingSource::Explicit,
        ));
    }
    let Some(event) = event else {
        return explicit;
    };
    let mut out: Vec<PayloadBinding> = Vec::new();
    for field in &event.fields {
        if let Some(binding) = explicit.iter().find(|binding| binding.field == field.name) {
            out.push(binding.clone());
            continue;
        }
        let param = scope.params.iter().find(|param| param.name == field.name);
        let feature = match (scope.own_record, scope.union) {
            (Some((package, class)), Some(union)) => class_features(union, package, class)
                .is_some_and(|features| features.iter().any(|f| f.name == field.name)),
            _ => false,
        };
        let expr = match (param, feature) {
            (Some(_), true) => {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_EMIT_PAYLOAD_TYPE} payload field '{}' of emission \
                             '{event_name}' on {label} is ambiguous: both a parameter and a \
                             feature of the own record are named '{}'",
                            field.name, field.name
                        ),
                        Some(emit.event.span),
                    )
                    .with_help(format!(
                        "bind it explicitly: `{0} = self.{0};` or `{0} = {0};`",
                        field.name
                    )),
                );
                continue;
            }
            (Some(_), false) => field.name.clone(),
            (None, true) => format!("self.{}", field.name),
            (None, false) => {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_EMIT_PAYLOAD_UNBOUND} payload field '{}' of emission \
                             '{event_name}' on {label} is unbound",
                            field.name
                        ),
                        Some(emit.event.span),
                    )
                    .with_help(format!(
                        "bind it in the emission's payload block: `emits {event_name} {{ {} = \
                         <expression>; }}`",
                        field.name
                    )),
                );
                continue;
            }
        };
        let expected = Ty::from_type_ref(&field.ty);
        if let Some(found) = type_binding(
            &expr,
            None,
            &field.name,
            event_name,
            emit.event.span,
            scope,
            local,
        ) {
            if found != expected {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_EMIT_PAYLOAD_TYPE} payload field '{}' of emission \
                             '{event_name}' on {label} expects {expected}, but the implicit \
                             source '{expr}' is {found}",
                            field.name
                        ),
                        Some(emit.event.span),
                    )
                    .with_help(format!(
                        "bind it explicitly: `{} = <expression>;`",
                        field.name
                    )),
                );
            }
        }
        out.push(PayloadBinding::new(
            field.name.clone(),
            expr,
            BindingSource::Implicit,
        ));
    }
    out
}
