//! Case versioning and compatibility (CM7, issue pherolang#431): the
//! classifier names every difference between two definitions as additive or
//! breaking under a test-citable rule (`CV1`–`CV5`), and the version rule
//! (`CV6`/`CV7`) refuses a breaking change without a major bump. The base
//! definition is the committed `lending` conformance case.

use phero_backend_cmmn::compat::{check_versions, classify, report, Impact, ReportLine};
use phero_ir::cmmn::{CaseDef, CmmnModel, ControlRules, PlanItem, PlanItemKind, PlanningMode};

fn lending() -> CaseDef {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(root.join("tests/conformance/cmmn/lending.cmmn.json"))
        .expect("lending artifact");
    let mut case = CmmnModel::from_json(&text)
        .expect("deserialize")
        .cases
        .remove(0);
    case.version = Some("1.0.0".to_string());
    case
}

fn item<'a>(case: &'a mut CaseDef, name: &str) -> &'a mut PlanItem {
    case.plan_items
        .iter_mut()
        .find(|item| item.name == name)
        .expect("plan item")
}

fn rules(old: &CaseDef, new: &CaseDef) -> Vec<(&'static str, Impact)> {
    classify(old, new)
        .changes
        .iter()
        .map(|change| (change.rule, change.impact))
        .collect()
}

fn milestone(name: &str, required: bool) -> PlanItem {
    PlanItem {
        name: name.to_string(),
        description: None,
        kind: PlanItemKind::Milestone,
        entry: Vec::new(),
        exit: Vec::new(),
        control: required.then_some(ControlRules {
            required: true,
            manual_activation: None,
            repetition: false,
        }),
        planning: PlanningMode::None,
        decision_task: None,
        requires: None,
        requires_ref: None,
        emits: Vec::new(),
    }
}

#[test]
fn an_identical_definition_is_unchanged() {
    let case = lending();
    let classification = classify(&case, &case);
    assert!(classification.changes.is_empty());
    assert_eq!(classification.impact(), None);
    assert_eq!(check_versions(&classification), None);
}

#[test]
fn cv1_a_new_optional_milestone_is_additive_a_new_required_one_breaking() {
    let old = lending();
    let mut new = old.clone();
    new.plan_items.push(milestone("Celebrated", false));
    assert_eq!(rules(&old, &new), [("CV1", Impact::Additive)]);
    new.plan_items.push(milestone("Audited", true));
    assert_eq!(
        rules(&old, &new),
        [("CV1", Impact::Additive), ("CV1", Impact::Breaking)]
    );
}

#[test]
fn cv1_removing_or_renaming_an_item_is_breaking() {
    let old = lending();
    let mut new = old.clone();
    item(&mut new, "ScoreApplication").name = "Score".to_string();
    let classification = classify(&old, &new);
    assert!(classification
        .changes
        .iter()
        .any(|change| change.rule == "CV1"
            && change.impact == Impact::Breaking
            && change.detail == "plan item 'ScoreApplication' was removed or renamed"));
}

#[test]
fn cv2_an_added_when_tightens_a_dropped_when_relaxes() {
    let old = lending();
    let mut tightened = old.clone();
    item(&mut tightened, "AssessmentComplete").entry[0].when = Some("financials.size() > 1".into());
    assert_eq!(rules(&old, &tightened), [("CV2", Impact::Breaking)]);

    let mut relaxed = old.clone();
    item(&mut relaxed, "ScoreApplication").entry[0].when = None;
    assert_eq!(rules(&old, &relaxed), [("CV2", Impact::Additive)]);
}

#[test]
fn cv2_a_new_alternative_entry_criterion_relaxes() {
    let old = lending();
    let mut new = old.clone();
    let mut alternative = item(&mut new, "ApplicationReady").entry[0].clone();
    alternative.on_parts.clear();
    alternative.when = Some("financials.size() > 0".into());
    item(&mut new, "ApplicationReady").entry.push(alternative);
    assert_eq!(rules(&old, &new), [("CV2", Impact::Additive)]);
}

#[test]
fn cv3_changing_a_case_file_item_type_is_breaking() {
    let old = lending();
    let mut new = old.clone();
    new.case_file[0].ty = phero_ir::TypeRef::Primitive(phero_ir::PrimitiveType::String);
    assert_eq!(rules(&old, &new), [("CV3", Impact::Breaking)]);
}

#[test]
fn cv4_a_new_role_is_additive_a_changed_actor_breaking() {
    let old = lending();
    let mut new = old.clone();
    let mut role = new.roles[0].clone();
    role.name = "auditor".to_string();
    new.roles.push(role);
    assert_eq!(rules(&old, &new), [("CV4", Impact::Additive)]);
    new.roles[0].actor = Some("Someone".to_string());
    assert_eq!(
        rules(&old, &new),
        [("CV4", Impact::Breaking), ("CV4", Impact::Additive)]
    );
}

#[test]
fn cv5_a_changed_execute_binding_is_breaking() {
    let old = lending();
    let mut new = old.clone();
    if let PlanItemKind::Service(service) = &mut item(&mut new, "ScoreApplication").kind {
        service.execute = "lending.CreditAssessmentService.rescore".to_string();
    }
    assert_eq!(rules(&old, &new), [("CV5", Impact::Breaking)]);
}

#[test]
fn cv6_a_breaking_change_needs_a_major_bump() {
    let old = lending();
    let mut new = old.clone();
    new.plan_items.push(milestone("Audited", true));
    new.version = Some("1.1.0".to_string());
    let violation = check_versions(&classify(&old, &new)).expect("CV6");
    assert_eq!(violation.rule, "CV6");
    assert!(
        violation.message.contains("1.0.0 -> 1.1.0"),
        "{}",
        violation.message
    );

    new.version = Some("2.0.0".to_string());
    assert_eq!(check_versions(&classify(&old, &new)), None);
}

#[test]
fn cv6_an_additive_change_needs_no_bump() {
    let old = lending();
    let mut new = old.clone();
    new.plan_items.push(milestone("Celebrated", false));
    assert_eq!(check_versions(&classify(&old, &new)), None);
}

#[test]
fn cv7_a_breaking_change_between_unversioned_definitions_is_refused() {
    let mut old = lending();
    old.version = None;
    let mut new = old.clone();
    new.plan_items.push(milestone("Audited", true));
    assert_eq!(
        check_versions(&classify(&old, &new)).expect("CV7").rule,
        "CV7"
    );
}

/// The public report (pherolang#471) is the CLI's `--against` text: header
/// and change lines as info, refusals as errors, and an incompatible verdict
/// on a CV6 violation or a removed case.
#[test]
fn the_public_report_renders_the_cli_text() {
    let old = lending();
    let mut new = old.clone();
    new.plan_items.push(milestone("Audited", true));
    new.version = Some("1.1.0".to_string());
    let rendered = report(std::slice::from_ref(&old), std::slice::from_ref(&new));
    assert!(!rendered.compatible);
    assert_eq!(
        rendered.info().collect::<Vec<_>>(),
        [
            format!("case {} 1.0.0 -> 1.1.0: breaking", old.name).as_str(),
            "  CV1 breaking: new required milestone 'Audited'",
        ]
    );
    let errors: Vec<_> = rendered.errors().collect();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].ends_with("(CV6)"), "{}", errors[0]);
    assert!(rendered.to_string().contains("\nerror: case "));

    let unchanged = report(std::slice::from_ref(&old), std::slice::from_ref(&old));
    assert!(unchanged.compatible);
    assert_eq!(
        unchanged.lines,
        [ReportLine::Info(format!(
            "case {} 1.0.0 -> 1.0.0: unchanged",
            old.name
        ))]
    );

    let removed = report(std::slice::from_ref(&old), &[]);
    assert!(!removed.compatible);
    assert!(removed.errors().next().unwrap().ends_with("(CV1)"));
}

/// CV8 (pherolang#463): adding a start trigger is additive; changing or
/// removing one is breaking.
#[test]
fn cv8_a_new_start_trigger_is_additive_a_changed_one_breaking() {
    use phero_ir::cmmn::{CaseFileTransition, CaseStart, OnPart};
    let old = lending();
    let mut new = old.clone();
    let start = |transition| CaseStart {
        item: "borrower".to_string(),
        on: OnPart::CaseFile {
            item: "borrower".to_string(),
            transition,
        },
    };
    new.start = Some(start(CaseFileTransition::Create));
    assert_eq!(rules(&old, &new), [("CV8", Impact::Additive)]);
    assert_eq!(rules(&new, &old), [("CV8", Impact::Breaking)]);
    let mut changed = new.clone();
    changed.start = Some(start(CaseFileTransition::Update));
    assert_eq!(rules(&new, &changed), [("CV8", Impact::Breaking)]);
}

/// CV5 (pherolang#467): a changed parameter binding is breaking.
#[test]
fn cv5_a_changed_parameter_binding_is_breaking() {
    let old = lending();
    let mut new = old.clone();
    if let PlanItemKind::Service(service) = &mut item(&mut new, "ScoreApplication").kind {
        assert!(
            !service.parameters.is_empty(),
            "the fixture binds its inputs"
        );
        service.parameters[0].item = "borrower".to_string();
    }
    assert_eq!(rules(&old, &new), [("CV5", Impact::Breaking)]);
}
