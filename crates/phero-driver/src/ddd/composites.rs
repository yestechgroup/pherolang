//! Composite service operations (pherolang#525): an operation that runs an
//! ordered list of injected service operations as **one unit of work**.
//!
//! ```text
//! onboard => [WorkerService.register, EmploymentService.start { worker = register }]
//!     capability Onboard
//!     emits WorkerOnboarded { workerId = register.id; };
//! ```
//!
//! Stage 4 lowers a composite's steps by name ([`authored_steps`]) and
//! refuses the clauses a composite cannot carry ([`refuse_composite_clauses`],
//! `E0440`). Everything else needs every service's lowered signature and
//! every DTO shape, so it runs as a Stage 7 deferred pass
//! ([`check_composites`]):
//!
//! - every step names an injected service's operation (`E0433`) that is
//!   public (`E0434`), a body operation (`E0435` — a body-less declaration
//!   is an abstract hook and a delegation has no input boundary), and not a
//!   composite itself (`E0436`);
//! - each step's input is exactly one DTO-typed parameter (`E0437`);
//! - the bindings resolve: explicit `{ member = step }` bindings name an
//!   input member typed as the class an earlier step returns (`E0438`), and
//!   a member binds implicitly when it is the input's only member of a class
//!   exactly one earlier step returns — any other match is ambiguous
//!   (`E0439`) unless an explicit binding names that class;
//! - the composite's `throws` covers every step's (`E0377`, the delegation
//!   superset rule);
//! - the `emits` payloads bind against the steps' returned records, each
//!   under its step's operation name.
//!
//! A step's **returned record** is its single-valued domain class return
//! type, or the source class of a DTO it returns; emission payloads see it
//! typed as that class.

use phero_diagnostics::ddd::{
    E_COMPOSITE_AMBIGUOUS_BINDING, E_COMPOSITE_BINDING, E_COMPOSITE_CLAUSE, E_COMPOSITE_NESTED,
    E_COMPOSITE_PROTECTED_STEP, E_COMPOSITE_STEP_INPUT, E_COMPOSITE_STEP_NOT_EXECUTABLE,
    E_COMPOSITE_UNKNOWN_STEP, E_NARROWED_DELEGATION_THROWS,
};
use phero_ir::ddd::{DddModel, DddParam, DddTypeRef, DtoShape, StepBinding, StepRef};
use phero_ir::TypeRef;
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;

use super::emissions::{lower_emissions, EmissionScope};
use super::errors::ErrorTable;
use super::ServiceEntry;

/// The authored shape of one service operation, recorded in the service
/// registry so a composite can judge its steps.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpShape {
    is_protected: bool,
    has_body: bool,
    is_delegation: bool,
    is_composite: bool,
}

impl OpShape {
    /// The shape of `op` as written.
    pub(crate) fn of(op: &dsl::DddServiceOp) -> Self {
        Self {
            is_protected: op.is_protected,
            has_body: op.body.is_some(),
            is_delegation: op.delegation.is_some(),
            is_composite: op.is_composite(),
        }
    }
}

/// A composite operation awaiting the completed registries.
pub(crate) struct CompositeCheck<'a> {
    /// The declaring module.
    pub(crate) module: String,
    /// The declaring service.
    pub(crate) service: String,
    /// The authored operation.
    pub(crate) op: &'a dsl::DddServiceOp,
    /// The operation label the messages embed.
    pub(crate) context: String,
    /// The declaring service's `inject` names.
    pub(crate) injected: Vec<String>,
    /// The operation's resolved `throws` names.
    pub(crate) throws: Vec<String>,
}

/// What the deferred pass reads besides the registries.
pub(crate) struct CompositeScope<'a> {
    pub(crate) source: &'a str,
    pub(crate) error_table: &'a ErrorTable,
    pub(crate) union: Option<&'a phero_ir::Model>,
    pub(crate) context: Option<&'a phero_expr::TypeContext>,
    pub(crate) events: &'a [(String, phero_ir::events::EventModel)],
}

/// The steps as written, bindings left for the deferred pass.
pub(crate) fn authored_steps(op: &dsl::DddServiceOp) -> Vec<StepRef> {
    op.steps
        .iter()
        .map(|step| StepRef::new(step.target.full_name(), step.operation.text.clone()))
        .collect()
}

/// `E0440` — a composite has no own record, so it takes no `transition`
/// and no `when` guard; and it takes no `invokes` clause (each step applies
/// its own).
pub(crate) fn refuse_composite_clauses(
    op: &dsl::DddServiceOp,
    context: &str,
    local: &mut Vec<Diagnostic>,
) {
    let mut refuse = |clause: &str, span| {
        local.push(
            Diagnostic::error(
                format!("{E_COMPOSITE_CLAUSE} composite {context} cannot carry {clause}"),
                Some(span),
            )
            .with_help(
                "a composite runs its steps as one unit; move the clause onto the step \
                 operation it belongs to",
            ),
        );
    };
    if let Some(transition) = &op.transition {
        refuse("a `transition` binding", transition.span);
    }
    if let Some(condition) = op.condition {
        refuse("a `when` guard", condition);
    }
    if let Some(first) = op.invokes.first() {
        refuse("an `invokes` clause", first.name.span);
    }
}

/// What the pass learned about one step, when it resolved.
struct StepInfo<'m> {
    service: String,
    operation: String,
    /// The step's input DTO shape (exactly one DTO parameter).
    input: Option<&'m DtoShape>,
    /// The class of the record the step returns.
    returned: Option<(String, String)>,
    /// The step's resolved `throws` names.
    throws: Vec<String>,
}

/// The Stage 7 deferred pass over every composite of the application.
pub(crate) fn check_composites(
    checks: &[CompositeCheck<'_>],
    services: &[(String, ServiceEntry)],
    model: &mut DddModel,
    scope: &CompositeScope<'_>,
) -> Vec<Diagnostic> {
    let mut local = Vec::new();
    let mut resolved: Vec<(usize, Vec<StepRef>, Vec<phero_ir::ddd::EventRef>)> = Vec::new();
    for (index, check) in checks.iter().enumerate() {
        let infos = resolve_steps(check, services, model, &mut local);
        let steps = check
            .op
            .steps
            .iter()
            .enumerate()
            .map(|(position, step)| {
                let bindings = match &infos[position] {
                    Some(info) => {
                        bind_step(check, position, step, info, &infos, scope.union, &mut local)
                    }
                    None => Vec::new(),
                };
                StepRef::new(step.target.full_name(), step.operation.text.clone())
                    .with_bindings(bindings)
            })
            .collect();
        check_throws_superset(check, &infos, services, scope.error_table, &mut local);
        let emitted = lower_composite_emissions(check, &infos, scope, &mut local);
        resolved.push((index, steps, emitted));
    }
    for (index, steps, emitted) in resolved {
        let check = &checks[index];
        if let Some(operation) = find_operation_mut(model, check) {
            operation.steps = steps;
            operation.emitted_refs = emitted;
        }
    }
    local
}

/// The lowered composite operation `check` names.
fn find_operation_mut<'m>(
    model: &'m mut DddModel,
    check: &CompositeCheck<'_>,
) -> Option<&'m mut phero_ir::ddd::ServiceOperation> {
    model
        .modules
        .iter_mut()
        .filter(|module| module.name == check.module)
        .flat_map(|module| module.services.iter_mut())
        .filter(|service| service.name == check.service)
        .flat_map(|service| service.operations.iter_mut())
        .find(|operation| operation.name == check.op.name.text && operation.is_composite())
}

/// Resolves every step of one composite (E0433–E0437); `None` marks a step
/// that failed (its own diagnostic already reported), so the binding checks
/// stay silent about it.
fn resolve_steps<'m>(
    check: &CompositeCheck<'_>,
    services: &[(String, ServiceEntry)],
    model: &'m DddModel,
    local: &mut Vec<Diagnostic>,
) -> Vec<Option<StepInfo<'m>>> {
    let mut seen: Vec<(String, String)> = Vec::new();
    check
        .op
        .steps
        .iter()
        .map(|step| {
            let service_name = step.target.full_name();
            let operation_name = step.operation.text.as_str();
            let label = format!(
                "step '{service_name}.{operation_name}' of composite {}",
                check.context
            );
            let key = (service_name.clone(), operation_name.to_string());
            if seen.contains(&key) {
                local.push(
                    Diagnostic::error(
                        format!("{E_COMPOSITE_UNKNOWN_STEP} {label} is already listed"),
                        Some(step.span),
                    )
                    .with_help("a composite runs each step once; drop the repeated step"),
                );
                return None;
            }
            seen.push(key);
            let Some((_, entry)) = services.iter().find(|(name, _)| *name == service_name) else {
                // An injected name that is no service: a repository or
                // search, or an unknown dependency rule 9 already reported.
                let detail = if check.injected.contains(&service_name) {
                    format!("'{service_name}' is not a service")
                } else {
                    format!(
                        "service '{}' does not inject '{service_name}'",
                        check.service
                    )
                };
                local.push(
                    Diagnostic::error(
                        format!("{E_COMPOSITE_UNKNOWN_STEP} {label} is unknown: {detail}"),
                        Some(step.span),
                    )
                    .with_help(format!(
                        "a step runs a public operation of a service `{}` injects \
                         (`inject {service_name};`)",
                        check.service
                    )),
                );
                return None;
            };
            if !check.injected.contains(&service_name) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_COMPOSITE_UNKNOWN_STEP} {label} is unknown: service '{}' \
                             does not inject '{service_name}'",
                            check.service
                        ),
                        Some(step.target.span),
                    )
                    .with_help(format!(
                        "add `inject {service_name};` to `{}`",
                        check.service
                    )),
                );
                return None;
            }
            let Some((_, shape)) = entry
                .op_shapes
                .iter()
                .find(|(name, _)| name == operation_name)
            else {
                local.push(Diagnostic::error(
                    format!(
                        "{E_COMPOSITE_UNKNOWN_STEP} {label} is unknown: service \
                         '{service_name}' has no operation '{operation_name}'"
                    ),
                    Some(step.operation.span),
                ));
                return None;
            };
            let mut ok = true;
            if shape.is_protected {
                local.push(
                    Diagnostic::error(
                        format!("{E_COMPOSITE_PROTECTED_STEP} {label} is protected"),
                        Some(step.span),
                    )
                    .with_help(
                        "a composite runs public operations only; drop `protected` from the \
                         step's operation",
                    ),
                );
                ok = false;
            }
            if shape.is_composite {
                local.push(
                    Diagnostic::error(
                        format!("{E_COMPOSITE_NESTED} {label} is itself a composite"),
                        Some(step.span),
                    )
                    .with_help("composites do not nest; list the inner composite's steps here"),
                );
                return None;
            }
            if !shape.has_body {
                let what = if shape.is_delegation {
                    "is a delegation, which has no input boundary"
                } else {
                    "has no body: a body-less operation is an abstract hook"
                };
                local.push(
                    Diagnostic::error(
                        format!("{E_COMPOSITE_STEP_NOT_EXECUTABLE} {label} {what}"),
                        Some(step.span),
                    )
                    .with_help(
                        "compose a body operation: `Type name(Dto input) => Repository { … }`",
                    ),
                );
                return None;
            }
            let lowered = model
                .modules
                .iter()
                .filter(|module| module.name == entry.module)
                .flat_map(|module| module.services.iter())
                .filter(|service| service.name == service_name)
                .flat_map(|service| service.operations.iter())
                .find(|operation| operation.name == operation_name)?;
            let input = match lowered.params.as_slice() {
                [param] if param.multiplicity.is_none() => match &param.type_ {
                    DddTypeRef::Dto { dto } => dto_shape(model, dto),
                    DddTypeRef::Domain(_) => None,
                },
                _ => None,
            };
            if input.is_none() {
                let written = if lowered.params.is_empty() {
                    "no parameter".to_string()
                } else {
                    let names: Vec<&str> = lowered
                        .params
                        .iter()
                        .map(|param| param.name.as_str())
                        .collect();
                    format!("'{}'", names.join("', '"))
                };
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_COMPOSITE_STEP_INPUT} {label} takes {written}; a step's input \
                             must be exactly one DTO parameter"
                        ),
                        Some(step.span),
                    )
                    .with_help(
                        "give the step's operation a single DTO parameter, so the composite's \
                         request has one well-defined part per step",
                    ),
                );
                ok = false;
            }
            let returned = returned_record(lowered, model);
            let throws = entry
                .op_throws
                .iter()
                .find(|(name, _)| name == operation_name)
                .map(|(_, throws)| throws.clone())
                .unwrap_or_default();
            ok.then(|| StepInfo {
                service: service_name.clone(),
                operation: operation_name.to_string(),
                input,
                returned,
                throws,
            })
        })
        .collect()
}

/// The DTO shape named `name` anywhere in the application.
fn dto_shape<'m>(model: &'m DddModel, name: &str) -> Option<&'m DtoShape> {
    model
        .modules
        .iter()
        .flat_map(|module| module.designs.iter())
        .filter_map(|design| design.dto_shape.as_ref())
        .find(|shape| shape.name == name)
}

/// The class of the record a step returns: a single-valued domain class
/// return type, or the source class of a returned DTO.
fn returned_record(
    operation: &phero_ir::ddd::ServiceOperation,
    model: &DddModel,
) -> Option<(String, String)> {
    if operation
        .return_multiplicity
        .as_ref()
        .is_some_and(|multiplicity| multiplicity.is_many())
    {
        return None;
    }
    match operation.return_type.as_ref()? {
        DddTypeRef::Domain(type_ref) => class_key(type_ref),
        DddTypeRef::Dto { dto } => class_key(dto_shape(model, dto)?.source.as_ref()?),
    }
}

fn class_key(type_ref: &TypeRef) -> Option<(String, String)> {
    match type_ref {
        TypeRef::Class { package, name } => Some((package.clone(), name.clone())),
        _ => None,
    }
}

/// The class an input member refers to, by identity: a single-valued
/// member typed as the class, or a selected member whose path is a
/// single-valued reference feature of the DTO's source class followed by
/// the referenced class's sole `id` feature (`person = person.id;`) — the
/// spelling a DTO uses, because a transport shape never embeds an entity.
fn member_class(
    member: &phero_ir::ddd::DtoMember,
    input: &DtoShape,
    union: Option<&phero_ir::Model>,
) -> Option<(String, String)> {
    if member
        .multiplicity
        .as_ref()
        .is_some_and(|multiplicity| multiplicity.is_many())
    {
        return None;
    }
    if let Some(class) = member.type_.as_domain().and_then(class_key) {
        return Some(class);
    }
    let union = union?;
    let [reference, identity] = member.path.as_slice() else {
        return None;
    };
    let (package, class) = class_key(input.source.as_ref()?)?;
    let feature = super::class_features(union, &package, &class)?
        .into_iter()
        .find(|feature| feature.name == *reference)?;
    if feature.multiplicity.is_many() {
        return None;
    }
    let target = class_key(&feature.type_)?;
    let id = identity_feature(union, &target)?;
    (id.name == *identity).then_some(target)
}

/// The sole identity feature of `class`: the one `id`-modified feature,
/// else (none declared) the feature named `id` — the body scope's rule.
fn identity_feature<'u>(
    union: &'u phero_ir::Model,
    (package, class): &(String, String),
) -> Option<&'u phero_ir::Feature> {
    let features = super::class_features(union, package, class)?;
    let ids: Vec<&phero_ir::Feature> = features
        .iter()
        .copied()
        .filter(|feature| feature.is_id)
        .collect();
    match ids.as_slice() {
        [id] => Some(id),
        [] => features.into_iter().find(|feature| feature.name == "id"),
        _ => None,
    }
}

/// `true` when `member` can hold the identity of a `class` record: it
/// refers to the class ([`member_class`]), or — referring to no class at
/// all — it is a single-valued member typed as the class's sole `id`
/// feature (the explicit-binding spelling for a standalone DTO's `String
/// personId;`).
fn holds_identity_of(
    member: &phero_ir::ddd::DtoMember,
    input: &DtoShape,
    class: &(String, String),
    union: Option<&phero_ir::Model>,
) -> bool {
    if let Some(referred) = member_class(member, input, union) {
        return referred == *class;
    }
    if member
        .multiplicity
        .as_ref()
        .is_some_and(|multiplicity| multiplicity.is_many())
    {
        return false;
    }
    let (Some(union), Some(type_)) = (union, member.type_.as_domain()) else {
        return false;
    };
    identity_feature(union, class).is_some_and(|id| id.type_ == *type_)
}

/// Resolves one step's bindings (E0438/E0439), in the input's member order.
fn bind_step(
    check: &CompositeCheck<'_>,
    position: usize,
    step: &dsl::DddStep,
    info: &StepInfo<'_>,
    infos: &[Option<StepInfo<'_>>],
    union: Option<&phero_ir::Model>,
    local: &mut Vec<Diagnostic>,
) -> Vec<StepBinding> {
    let Some(input) = info.input else {
        return Vec::new();
    };
    let label = format!(
        "step '{}.{}' of composite {}",
        info.service, info.operation, check.context
    );
    let mut bound: Vec<(String, usize)> = Vec::new();
    // Classes an explicit binding named: their remaining members are
    // request input, never ambiguous.
    let mut explicit_classes: Vec<(String, String)> = Vec::new();
    for binding in &step.bindings {
        let member_name = binding.member.text.as_str();
        let prefix = format!("{E_COMPOSITE_BINDING} binding '{member_name}' of {label}");
        let Some(member) = input
            .members
            .iter()
            .find(|member| member.name == member_name)
        else {
            local.push(
                Diagnostic::error(
                    format!("{prefix} names no member of its input '{}'", input.name),
                    Some(binding.member.span),
                )
                .with_help(format!("bind a member '{}' declares", input.name)),
            );
            continue;
        };
        if bound.iter().any(|(name, _)| name == member_name) {
            local.push(Diagnostic::error(
                format!("{prefix} binds the member twice"),
                Some(binding.span),
            ));
            continue;
        }
        let Some(source) = resolve_source(&binding.from, position, check, &prefix, local) else {
            continue;
        };
        let Some(source_info) = &infos[source] else {
            continue;
        };
        let Some(returned) = &source_info.returned else {
            local.push(
                Diagnostic::error(
                    format!(
                        "{prefix} binds step '{}.{}', which returns no record",
                        source_info.service, source_info.operation
                    ),
                    Some(binding.from.span),
                )
                .with_help("a binding source must return a domain class (or a DTO built from one)"),
            );
            continue;
        };
        if holds_identity_of(member, input, returned, union) {
            explicit_classes.push(returned.clone());
            bound.push((member_name.to_string(), source));
        } else {
            local.push(
                Diagnostic::error(
                    format!(
                        "{prefix} cannot hold the identity of the '{}' record step '{}.{}' \
                         returns",
                        returned.1, source_info.service, source_info.operation
                    ),
                    Some(binding.span),
                )
                .with_help(format!(
                    "bind a member that refers to '{}' (`{} = {}.id;` in a projection), or \
                     one typed as its `id` feature",
                    returned.1, member_name, member_name
                )),
            );
        }
    }
    // The implicit bindings: a class-typed member with exactly one earlier
    // step returning its class, and no other member of that class.
    let mut reported: Vec<(String, String)> = Vec::new();
    for member in &input.members {
        if bound.iter().any(|(name, _)| *name == member.name) {
            continue;
        }
        let Some(class) = member_class(member, input, union) else {
            continue;
        };
        if explicit_classes.contains(&class) {
            continue;
        }
        let sources: Vec<usize> = (0..position)
            .filter(|&earlier| {
                infos[earlier]
                    .as_ref()
                    .and_then(|info| info.returned.as_ref())
                    == Some(&class)
            })
            .collect();
        if sources.is_empty() {
            continue;
        }
        let members: Vec<&str> = input
            .members
            .iter()
            .filter(|candidate| member_class(candidate, input, union).as_ref() == Some(&class))
            .map(|candidate| candidate.name.as_str())
            .collect();
        if sources.len() == 1 && members.len() == 1 {
            bound.push((member.name.clone(), sources[0]));
            continue;
        }
        if reported.contains(&class) {
            continue;
        }
        reported.push(class.clone());
        let steps: Vec<String> = sources
            .iter()
            .filter_map(|&source| infos[source].as_ref())
            .map(|info| format!("{}.{}", info.service, info.operation))
            .collect();
        local.push(
            Diagnostic::error(
                format!(
                    "{E_COMPOSITE_AMBIGUOUS_BINDING} ambiguous implicit binding of a '{}' \
                     record on {label}: members '{}' and earlier steps '{}' match by class",
                    class.1,
                    members.join("', '"),
                    steps.join("', '")
                ),
                Some(step.span),
            )
            .with_help(format!(
                "name the binding: `{}.{} {{ {} = {} }}`",
                info.service,
                info.operation,
                members[0],
                sources
                    .first()
                    .and_then(|&source| infos[source].as_ref())
                    .map_or("step", |info| info.operation.as_str())
            )),
        );
    }
    let mut bindings: Vec<StepBinding> = input
        .members
        .iter()
        .filter_map(|member| {
            bound
                .iter()
                .find(|(name, _)| *name == member.name)
                .map(|(name, source)| StepBinding::new(name.clone(), *source))
        })
        .collect();
    bindings.dedup();
    bindings
}

/// Resolves a binding source to an earlier step's index: `register` names
/// the step by its operation, `WorkerService.register` by both.
fn resolve_source(
    from: &dsl::QualifiedName,
    position: usize,
    check: &CompositeCheck<'_>,
    prefix: &str,
    local: &mut Vec<Diagnostic>,
) -> Option<usize> {
    let (operation, service) = match from.segments.split_last() {
        Some((operation, [])) => (operation.text.as_str(), None),
        Some((operation, service)) => (
            operation.text.as_str(),
            Some(
                service
                    .iter()
                    .map(|segment| segment.text.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            ),
        ),
        None => return None,
    };
    let matches: Vec<usize> = check
        .op
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| {
            step.operation.text == operation
                && service
                    .as_ref()
                    .is_none_or(|service| step.target.full_name() == *service)
        })
        .map(|(index, _)| index)
        .collect();
    let written = from.full_name();
    match matches.as_slice() {
        [] => {
            local.push(
                Diagnostic::error(
                    format!("{prefix} names '{written}', which is not a step of the composite"),
                    Some(from.span),
                )
                .with_help("name an earlier step by its operation"),
            );
            None
        }
        [index] if *index < position => Some(*index),
        [index] => {
            let which = if *index == position {
                "the step itself"
            } else {
                "a later step"
            };
            local.push(
                Diagnostic::error(
                    format!(
                        "{prefix} names '{written}', which is {which}; a binding reads a record \
                         an earlier step returned"
                    ),
                    Some(from.span),
                )
                .with_help("reorder the steps so the source runs first"),
            );
            None
        }
        _ => {
            local.push(
                Diagnostic::error(
                    format!("{prefix} names '{written}', which several steps share"),
                    Some(from.span),
                )
                .with_help("qualify the source with its service: `Service.operation`"),
            );
            None
        }
    }
}

/// The DD7 superset rule over the steps (`E0377`): the composite's `throws`
/// covers every error any step declares.
fn check_throws_superset(
    check: &CompositeCheck<'_>,
    infos: &[Option<StepInfo<'_>>],
    services: &[(String, ServiceEntry)],
    error_table: &ErrorTable,
    local: &mut Vec<Diagnostic>,
) {
    for (step, info) in check.op.steps.iter().zip(infos) {
        let Some(info) = info else {
            continue;
        };
        let module = services
            .iter()
            .find(|(name, _)| *name == info.service)
            .map(|(_, entry)| entry.module.as_str())
            .unwrap_or_default();
        for missing in info
            .throws
            .iter()
            .filter(|name| !check.throws.contains(name))
        {
            let mut diagnostic = Diagnostic::error(
                format!(
                    "{E_NARROWED_DELEGATION_THROWS} composite {} narrows the throws of step \
                     '{}.{}': missing '{missing}'",
                    check.context, info.service, info.operation
                ),
                Some(step.span),
            );
            diagnostic = if error_table.is_private_to(missing, module) {
                diagnostic.with_help(format!(
                    "error '{missing}' is private to module '{module}'; declare it at \
                     application scope to use it across modules, then add it to this \
                     composite's `throws`"
                ))
            } else {
                diagnostic.with_help(format!(
                    "add `{missing}` to this composite's `throws` clause — any step's \
                     failure is the unit's failure"
                ))
            };
            local.push(diagnostic);
        }
    }
}

/// Lowers a composite's emissions with the steps' returned records in
/// scope, each under its step's operation name (only names one step uses).
fn lower_composite_emissions(
    check: &CompositeCheck<'_>,
    infos: &[Option<StepInfo<'_>>],
    scope: &CompositeScope<'_>,
    local: &mut Vec<Diagnostic>,
) -> Vec<phero_ir::ddd::EventRef> {
    let records: Vec<DddParam> = infos
        .iter()
        .flatten()
        .filter(|info| {
            check
                .op
                .steps
                .iter()
                .filter(|step| step.operation.text == info.operation)
                .count()
                == 1
        })
        .filter_map(|info| {
            info.returned.as_ref().map(|(package, name)| {
                DddParam::new(
                    info.operation.clone(),
                    DddTypeRef::domain(TypeRef::Class {
                        package: package.clone(),
                        name: name.clone(),
                    }),
                )
            })
        })
        .collect();
    lower_emissions(
        check.op,
        None,
        false,
        &EmissionScope {
            source: scope.source,
            label: &check.context,
            params: &records,
            own_record: None,
            union: scope.union,
            context: scope.context,
            events: scope.events,
        },
        local,
    )
}
