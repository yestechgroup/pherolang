//! The owned-case contract (CM1, issue pherolang#425, ADR 0014): the cases a
//! design module owns are re-checked from the artifact alone.
//!
//! An owned case compiled inside its design, so every reference a consumer
//! acts on must close **inside the same artifact**: an `execute` binding
//! carries its resolved [`OperationRef`] naming a service operation of this
//! application; a case-file item's [`CaseDesignRef`] names a module and a
//! design of that stereotype; role, decision, and criterion names close over
//! the case's own roles, plan items, and case-file items.

use std::collections::BTreeSet;

use phero_ir::cmmn::{CaseDef, OnPart, OperationRef, PlanItemKind};
use phero_ir::ddd::DddModel;

use crate::contract::{check_decision_ref_for_case, Violation};

/// Validates every module's owned cases.
pub(crate) fn validate_owned_cases(
    model: &DddModel,
    application: Option<&str>,
    violations: &mut Vec<Violation>,
) {
    for (module_index, module) in model.modules.iter().enumerate() {
        let mut names: BTreeSet<&str> = BTreeSet::new();
        for (case_index, owned) in module.cases.iter().enumerate() {
            let path = format!("modules[{module_index}].cases[{case_index}]");
            if owned.source.trim().is_empty() {
                violations.push(Violation::new(
                    format!("{path}.source"),
                    "an owned case must name the `case` member it came from",
                ));
            }
            let case = &owned.case;
            if case.name.trim().is_empty() {
                violations.push(Violation::new(
                    format!("{path}.case.name"),
                    "the case name must be non-empty",
                ));
            } else if !names.insert(case.name.as_str()) {
                violations.push(Violation::new(
                    format!("{path}.case.name"),
                    format!("duplicate case '{}' in module '{}'", case.name, module.name),
                ));
            }
            check_case(
                model,
                application,
                case,
                &format!("{path}.case"),
                violations,
            );
        }
    }
}

fn check_case(
    model: &DddModel,
    application: Option<&str>,
    case: &CaseDef,
    path: &str,
    violations: &mut Vec<Violation>,
) {
    let roles: BTreeSet<&str> = case.roles.iter().map(|role| role.name.as_str()).collect();
    let items: BTreeSet<&str> = case
        .plan_items
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    let files: BTreeSet<&str> = case
        .case_file
        .iter()
        .map(|item| item.name.as_str())
        .collect();

    for (index, role) in case.roles.iter().enumerate() {
        if let (Some(actor), Some(resolved)) = (&role.actor, &role.actor_ref) {
            if resolved.name != *actor {
                violations.push(Violation::new(
                    format!("{path}.roles[{index}].actorRef"),
                    format!(
                        "names '{}' but the role binds actor '{actor}'",
                        resolved.name
                    ),
                ));
            }
            if resolved.declared_in.trim().is_empty() {
                violations.push(Violation::new(
                    format!("{path}.roles[{index}].actorRef.declaredIn"),
                    "the declaring actor block must be non-empty",
                ));
            }
        } else if role.actor_ref.is_some() {
            violations.push(Violation::new(
                format!("{path}.roles[{index}].actorRef"),
                "a resolved actor needs the role's authored actor binding",
            ));
        }
    }

    for (index, item) in case.case_file.iter().enumerate() {
        let Some(design) = &item.design else {
            continue;
        };
        let item_path = format!("{path}.caseFile[{index}].design");
        match model
            .modules
            .iter()
            .find(|module| module.name == design.module)
        {
            None => violations.push(Violation::new(
                format!("{item_path}.module"),
                format!(
                    "names module '{}', which this artifact does not declare",
                    design.module
                ),
            )),
            Some(module) => {
                let found = module.designs.iter().any(|candidate| {
                    candidate.stereotype == design.stereotype
                        && candidate.type_ref.as_ref() == Some(&item.ty)
                });
                if !found {
                    violations.push(Violation::new(
                        item_path,
                        format!(
                            "module '{}' declares no {:?} design of the item's class",
                            design.module, design.stereotype
                        ),
                    ));
                }
            }
        }
    }

    for (index, item) in case.plan_items.iter().enumerate() {
        let item_path = format!("{path}.planItems[{index}]");
        match &item.kind {
            PlanItemKind::Task(task) => {
                if let Some(performer) = &task.performer {
                    if !roles.contains(performer.as_str()) {
                        violations.push(Violation::new(
                            format!("{item_path}.kind.value.performer"),
                            format!("names role '{performer}', which the case does not declare"),
                        ));
                    }
                }
            }
            PlanItemKind::Service(service) => match &service.execute_ref {
                None => violations.push(Violation::new(
                    format!("{item_path}.kind.value.executeRef"),
                    "an owned service task must carry its resolved operation",
                )),
                Some(resolved) => check_operation_ref(
                    model,
                    application,
                    &service.execute,
                    resolved,
                    &format!("{item_path}.kind.value.executeRef"),
                    violations,
                ),
            },
            PlanItemKind::Stage(stage) => {
                for (child_index, child) in stage.children.iter().enumerate() {
                    if !items.contains(child.as_str()) {
                        violations.push(Violation::new(
                            format!("{item_path}.kind.value.children[{child_index}]"),
                            format!("names plan item '{child}', which the case does not declare"),
                        ));
                    }
                }
            }
            PlanItemKind::Milestone | PlanItemKind::Timer(_) => {}
        }
        if let Some(binding) = &item.decision_task {
            for (field, names) in [("inputs", &binding.inputs), ("outputs", &binding.outputs)] {
                for (name_index, name) in names.iter().enumerate() {
                    if !files.contains(name.as_str()) {
                        violations.push(Violation::new(
                            format!("{item_path}.decisionTask.{field}[{name_index}]"),
                            format!(
                                "names case-file item '{name}', which the case does not declare"
                            ),
                        ));
                    }
                }
            }
            if let Some(resolved) = &binding.invokes_ref {
                check_decision_ref_for_case(
                    violations,
                    &format!("{item_path}.decisionTask.invokesRef"),
                    &binding.invokes,
                    resolved,
                );
            }
        }
        for (side, criteria) in [("entry", &item.entry), ("exit", &item.exit)] {
            for (criterion_index, criterion) in criteria.iter().enumerate() {
                for (part_index, part) in criterion.on_parts.iter().enumerate() {
                    let part_path =
                        format!("{item_path}.{side}[{criterion_index}].onParts[{part_index}]");
                    match part {
                        OnPart::Item { item: source, .. } if !items.contains(source.as_str()) => {
                            violations.push(Violation::new(
                                part_path,
                                format!(
                                    "watches plan item '{source}', which the case does not declare"
                                ),
                            ));
                        }
                        OnPart::CaseFile { item: source, .. }
                            if !files.contains(source.as_str()) =>
                        {
                            violations.push(Violation::new(
                                part_path,
                                format!(
                                    "watches case-file item '{source}', which the case does not declare"
                                ),
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// An owned case's `execute` companion must name a service operation of this
/// very artifact, spelled `<Application>.<module>.<Service>` (the
/// [`phero_ir::ddd::TargetRef`] identity), and agree with the authored
/// binding's trailing `Service.operation`.
fn check_operation_ref(
    model: &DddModel,
    application: Option<&str>,
    authored: &str,
    resolved: &OperationRef,
    path: &str,
    violations: &mut Vec<Violation>,
) {
    let service_name = resolved
        .service
        .rsplit('.')
        .next()
        .unwrap_or(resolved.service.as_str());
    let expected = match application {
        Some(application) => format!("{application}.{}.{service_name}", resolved.module),
        None => format!("{}.{service_name}", resolved.module),
    };
    if resolved.service != expected {
        violations.push(Violation::new(
            format!("{path}.service"),
            format!(
                "is '{}' but the service identity in module '{}' is '{expected}'",
                resolved.service, resolved.module
            ),
        ));
    }
    let authored_tail: Vec<&str> = authored.rsplitn(3, '.').collect();
    if authored_tail.len() < 2
        || authored_tail[0] != resolved.operation
        || authored_tail[1] != service_name
    {
        violations.push(Violation::new(
            path,
            format!(
                "resolves '{service_name}.{}' but the binding is written '{authored}'",
                resolved.operation
            ),
        ));
    }
    let operation_exists = model
        .modules
        .iter()
        .filter(|module| module.name == resolved.module)
        .flat_map(|module| &module.services)
        .filter(|service| service.name == service_name)
        .flat_map(|service| &service.operations)
        .any(|operation| operation.name == resolved.operation);
    if !operation_exists {
        violations.push(Violation::new(
            path,
            format!(
                "names operation '{}' of service '{service_name}' in module '{}', which this artifact does not declare",
                resolved.operation, resolved.module
            ),
        ));
    }
}
