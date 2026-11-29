//! The owned-case contract (CM1, issue pherolang#425, ADR 0014), checked
//! from the artifact alone: the committed owned-case golden is
//! contract-complete, and a hand-edited companion that no longer closes
//! inside the artifact is refused with a violation naming its JSON path.

use std::path::Path;

use phero_backend_ddd::check_contract;
use phero_ir::cmmn::PlanItemKind;
use phero_ir::ddd::DddModel;

fn golden() -> DddModel {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/ddd/owned-cases.ddd.json");
    let text = std::fs::read_to_string(&path).expect("owned-case golden");
    DddModel::from_json(&text).expect("deserialize")
}

fn service_task<'a>(model: &'a mut DddModel, name: &str) -> &'a mut phero_ir::cmmn::ServiceDef {
    let item = model.modules[0].cases[0]
        .case
        .plan_items
        .iter_mut()
        .find(|item| item.name == name)
        .expect("plan item");
    match &mut item.kind {
        PlanItemKind::Service(service) => service,
        _ => panic!("{name} is a service task"),
    }
}

#[test]
fn the_owned_case_golden_is_contract_complete() {
    let violations = check_contract(&golden());
    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn an_execute_companion_naming_an_undeclared_operation_is_refused() {
    let mut model = golden();
    service_task(&mut model, "Raise")
        .execute_ref
        .as_mut()
        .expect("executeRef")
        .operation = "vanish".to_string();
    let violations = check_contract(&model);
    assert!(
        violations.iter().any(|violation| violation
            .path
            .ends_with("planItems[2].kind.value.executeRef")
            && violation.message.contains("'vanish'")),
        "{violations:?}"
    );
}

#[test]
fn an_owned_service_task_without_its_companion_is_refused() {
    let mut model = golden();
    service_task(&mut model, "Raise").execute_ref = None;
    let violations = check_contract(&model);
    assert!(
        violations.iter().any(|violation| violation
            .message
            .contains("must carry its resolved operation")),
        "{violations:?}"
    );
}

#[test]
fn a_case_file_design_ref_naming_an_unknown_module_is_refused() {
    let mut model = golden();
    model.modules[0].cases[0].case.case_file[0]
        .design
        .as_mut()
        .expect("design ref")
        .module = "elsewhere".to_string();
    let violations = check_contract(&model);
    assert!(
        violations
            .iter()
            .any(|violation| violation.path == "modules[0].cases[0].case.caseFile[0].design.module"),
        "{violations:?}"
    );
}

#[test]
fn a_dangling_performer_is_refused() {
    let mut model = golden();
    for item in &mut model.modules[0].cases[0].case.plan_items {
        if let PlanItemKind::Task(task) = &mut item.kind {
            task.performer = Some("ghost".to_string());
        }
    }
    let violations = check_contract(&model);
    assert!(
        violations
            .iter()
            .any(|violation| violation.message.contains("names role 'ghost'")),
        "{violations:?}"
    );
}
