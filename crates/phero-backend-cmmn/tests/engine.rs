//! The reference lowering stays honest (pherolang#432): every committed
//! `CaseDefinition` golden this backend emits is deserialized by the real
//! cmmn-rs engine (`cmmn_json::deserialize_case_definition` — parse,
//! validate, rehydrate the FEEL if-parts) and accepted by
//! `CaseEngine::new`, and the two canonical cases are driven through a smoke
//! scenario. The engine is a dev-dependency of this crate only (the
//! `cedar-policy` precedent): the backend never links it.
//!
//! The goldens are byte-pinned by `tests/generate.rs` and `tests/examples.rs`;
//! this suite pins that the bytes are *runnable*, not merely stable.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeZone, Utc};
use cmmn_core::definition::{CaseDefinition, TaskCompositionKind};
use cmmn_core::ids::{CaseFileItemId, CaseId, PlanItemDefinitionId};
use cmmn_core::runtime::{CaseInstance, PlanItemState};
use cmmn_engine::{
    CaseAction, CaseEngine, TaskExecutionError, TaskExecutor, TaskRequest, TaskResult,
};
use serde_json::json;

/// Every `CaseDefinition` golden the backend's suites pin, workspace-relative.
const GOLDENS: &[&str] = &[
    "tests/conformance/cmmn/lending.case.json",
    "examples/artifacts/support.case.json",
];

fn read_golden(path: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn definition(path: &str) -> CaseDefinition {
    cmmn_json::deserialize_case_definition(&read_golden(path))
        .unwrap_or_else(|e| panic!("cmmn-rs rejects the `{path}` golden: {e}"))
}

#[test]
fn every_golden_deserializes_and_builds_an_engine() {
    for path in GOLDENS {
        let def = definition(path);
        CaseEngine::new(def).unwrap_or_else(|e| panic!("cmmn-rs refuses `{path}`: {e}"));
    }
}

#[test]
fn the_golden_list_covers_every_committed_case_definition() {
    // A new `*.case.json` golden must join GOLDENS, or it is pinned
    // byte-for-byte but never run.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for dir in ["tests/conformance/cmmn", "examples/artifacts"] {
        for entry in std::fs::read_dir(root.join(dir)).expect(dir) {
            let name = entry.expect("dir entry").file_name();
            let name = name.to_string_lossy();
            if name.ends_with(".case.json") {
                found.push(format!("{dir}/{name}"));
            }
        }
    }
    found.sort();
    let mut listed: Vec<String> = GOLDENS.iter().map(|s| s.to_string()).collect();
    listed.sort();
    assert_eq!(
        found, listed,
        "GOLDENS must list every committed .case.json"
    );
}

/// Answers every composed (`Process`) task as completed with no outputs,
/// recording the `process_ref` it was asked to run — the executor seam the
/// backend keys service and decision tasks on.
#[derive(Debug, Default)]
struct RecordingExecutor {
    calls: Mutex<Vec<String>>,
    /// The mapped inputs of every call (pherolang#467), as
    /// `(parameter, value)` pairs.
    inputs: Mutex<Vec<Vec<(String, serde_json::Value)>>>,
}

impl TaskExecutor for RecordingExecutor {
    fn execute(&self, request: &TaskRequest) -> Result<TaskResult, TaskExecutionError> {
        self.calls
            .lock()
            .expect("executor lock")
            .push(request.reference.clone().unwrap_or_default());
        self.inputs.lock().expect("executor lock").push(
            request
                .inputs
                .iter()
                .map(|input| {
                    (
                        input.parameter.clone(),
                        input.value.clone().unwrap_or_default(),
                    )
                })
                .collect(),
        );
        Ok(TaskResult {
            completed: true,
            outputs: Vec::new(),
        })
    }
}

fn engine(path: &str, executor: Arc<RecordingExecutor>) -> CaseEngine {
    CaseEngine::new(definition(path))
        .expect("engine")
        .with_task_executor(TaskCompositionKind::Process, executor)
}

fn t(minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 29, 9, minute, 0)
        .single()
        .expect("timestamp")
}

fn state_of(case: &CaseInstance, name: &str) -> PlanItemState {
    let id = CaseEngine::find_instance(case, &PlanItemDefinitionId::new(name))
        .unwrap_or_else(|| panic!("no `{name}` instance"));
    case.plan_item(&id).expect("plan item").state()
}

/// Starts `name` when it is `Enabled` — the knowledge worker's manual
/// activation (a stage or task with no control rule comes up `Enabled`,
/// CMMN 1.1 §8.6.1); an `Active` item is left alone.
fn activate(engine: &CaseEngine, case: &mut CaseInstance, name: &str, at: DateTime<Utc>) {
    if state_of(case, name) != PlanItemState::Enabled {
        return;
    }
    let id = CaseEngine::find_instance(case, &PlanItemDefinitionId::new(name))
        .unwrap_or_else(|| panic!("no `{name}` instance"));
    engine
        .apply(case, CaseAction::Start(id), at)
        .unwrap_or_else(|e| panic!("start `{name}`: {e}"));
}

fn complete_item(engine: &CaseEngine, case: &mut CaseInstance, name: &str, at: DateTime<Utc>) {
    let id = CaseEngine::find_instance(case, &PlanItemDefinitionId::new(name))
        .unwrap_or_else(|| panic!("no `{name}` instance"));
    engine
        .apply(case, CaseAction::Complete(id), at)
        .unwrap_or_else(|e| panic!("complete `{name}`: {e}"));
}

#[test]
fn support_refund_desk_runs_triage_then_the_designed_service() {
    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("examples/artifacts/support.case.json", executor.clone());
    let (mut case, _) = engine.start(CaseId::new("refund_1"), t(0)).expect("start");

    // The stage waits on the ticket's creation (`entry on ticket.create`).
    assert_eq!(state_of(&case, "Assessment"), PlanItemState::Available);
    engine
        .apply(
            &mut case,
            CaseAction::CaseFileCreate(
                CaseFileItemId::new("ticket"),
                Some(json!({"ticketNo": "T-1"})),
            ),
            t(1),
        )
        .expect("create ticket");
    engine
        .apply(
            &mut case,
            CaseAction::CaseFileCreate(CaseFileItemId::new("requested_cents"), Some(json!(2500))),
            t(1),
        )
        .expect("record the requested amount");
    activate(&engine, &mut case, "Assessment", t(2));
    assert_eq!(state_of(&case, "Assessment"), PlanItemState::Active);

    // Triage is the human step; nothing automated has run yet.
    activate(&engine, &mut case, "ReviewTicket", t(3));
    assert_eq!(state_of(&case, "ReviewTicket"), PlanItemState::Active);
    assert!(executor.calls.lock().expect("lock").is_empty());
    complete_item(&engine, &mut case, "ReviewTicket", t(4));

    // The designed service is the next automated step, run through the
    // executor seam keyed by its `execute` binding.
    activate(&engine, &mut case, "AssessRefund", t(5));
    let calls = executor.calls.lock().expect("lock").clone();
    assert_eq!(
        calls.first().map(String::as_str),
        Some("support.TicketService.raiseRefund"),
        "the service task runs through the executor seam: {calls:?}"
    );
    assert_eq!(state_of(&case, "AssessRefund"), PlanItemState::Completed);

    // The parameter mappings (pherolang#467) hand the operation its
    // arguments: `ticketNo` read off the ticket (`value.ticketNo`), `cents`
    // from the requested amount.
    let inputs = executor.inputs.lock().expect("lock").clone();
    assert_eq!(
        inputs.first().cloned().unwrap_or_default(),
        [
            ("ticketNo".to_string(), json!("T-1")),
            ("cents".to_string(), json!(2500)),
        ]
    );
}

#[test]
fn support_refund_desk_observes_the_tickets_resolve_transition() {
    // `entry on ticket.resolve;` lowers to a case-file update whose state is
    // `Resolved` (pherolang#452): the host reflects each save of the
    // by-identity ticket into the case file.
    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("examples/artifacts/support.case.json", executor);
    let (mut case, _) = engine.start(CaseId::new("refund_2"), t(0)).expect("start");
    let update = |engine: &CaseEngine, case: &mut CaseInstance, state: &str, at| {
        engine
            .apply(
                case,
                CaseAction::CaseFileUpdate(
                    CaseFileItemId::new("ticket"),
                    Some(json!({"ticketNo": "T-2", "state": state})),
                ),
                at,
            )
            .unwrap_or_else(|e| panic!("update ticket to {state}: {e}"));
    };
    engine
        .apply(
            &mut case,
            CaseAction::CaseFileCreate(
                CaseFileItemId::new("ticket"),
                Some(json!({"ticketNo": "T-2", "state": "Open"})),
            ),
            t(1),
        )
        .expect("create ticket");
    assert_eq!(state_of(&case, "TicketSettled"), PlanItemState::Available);

    // Claiming is another transition: the milestone keeps waiting.
    update(&engine, &mut case, "InProgress", t(2));
    assert_eq!(state_of(&case, "TicketSettled"), PlanItemState::Available);

    // `resolve` lands the ticket in `Resolved`: the milestone occurs.
    update(&engine, &mut case, "Resolved", t(3));
    assert_eq!(state_of(&case, "TicketSettled"), PlanItemState::Completed);
}

#[test]
fn support_refund_desk_observes_a_domain_event_through_its_listener() {
    // `entry on ticket.RefundRequested;` watches a domain event the ticket's
    // aggregate emits; the lowering bridges it through a host-raised `User`
    // listener (pherolang#452). The host finds the listener in the wiring
    // table and raises it when the emitting operation's outbox row lands.
    let artifact =
        phero_ir::cmmn::CmmnModel::from_json(&read_golden("examples/artifacts/support.cmmn.json"))
            .expect("support case artifact");
    let wiring = phero_backend_cmmn::external_listeners(&artifact);
    let listener = wiring
        .iter()
        .find(|listener| {
            listener.case == "RefundDesk"
                && matches!(
                    &listener.trigger,
                    phero_backend_cmmn::ExternalTrigger::DomainEvent { item, event, operations }
                        if item == "ticket"
                            && event == "RefundRequested"
                            && operations == &["TicketService.raiseRefund".to_string()]
                )
        })
        .unwrap_or_else(|| panic!("no RefundRequested listener in {wiring:?}"));
    // The design owns the same case: its wiring table is the same one.
    let design =
        phero_ir::ddd::DddModel::from_json(&read_golden("examples/artifacts/support.ddd.json"))
            .expect("support design artifact");
    assert_eq!(
        phero_backend_cmmn::external_listeners_owned(&design),
        wiring
    );

    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("examples/artifacts/support.case.json", executor);
    let (mut case, _) = engine.start(CaseId::new("refund_3"), t(0)).expect("start");
    assert_eq!(
        state_of(&case, &listener.listener),
        PlanItemState::Available
    );
    assert_eq!(state_of(&case, "RefundRaised"), PlanItemState::Available);

    // Case-file traffic alone does not raise it.
    engine
        .apply(
            &mut case,
            CaseAction::CaseFileCreate(
                CaseFileItemId::new("ticket"),
                Some(json!({"ticketNo": "T-3", "state": "Open"})),
            ),
            t(1),
        )
        .expect("create ticket");
    assert_eq!(state_of(&case, "RefundRaised"), PlanItemState::Available);

    // The outbox row lands: the host raises the listener; the milestone occurs.
    let id = CaseEngine::find_instance(&case, &PlanItemDefinitionId::new(&listener.listener))
        .expect("listener instance");
    engine
        .apply(&mut case, CaseAction::UserEvent(id), t(2))
        .expect("raise the RefundRequested listener");
    assert_eq!(
        state_of(&case, &listener.listener),
        PlanItemState::Completed
    );
    assert_eq!(state_of(&case, "RefundRaised"), PlanItemState::Completed);
}

#[test]
fn lending_case_reaches_assessment_after_intake() {
    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("tests/conformance/cmmn/lending.case.json", executor);
    let (mut case, _) = engine.start(CaseId::new("loan_1"), t(0)).expect("start");

    activate(&engine, &mut case, "Intake", t(1));
    activate(&engine, &mut case, "VerifyBorrower", t(2));
    assert_eq!(state_of(&case, "VerifyBorrower"), PlanItemState::Active);
    complete_item(&engine, &mut case, "VerifyBorrower", t(3));

    // `ApplicationReady` occurs on intake, which opens the assessment.
    assert_eq!(
        state_of(&case, "ApplicationReady"),
        PlanItemState::Completed
    );
    activate(&engine, &mut case, "Assessment", t(4));
    assert_eq!(state_of(&case, "Assessment"), PlanItemState::Active);
    activate(&engine, &mut case, "CreditAssessment", t(5));
    assert_eq!(state_of(&case, "CreditAssessment"), PlanItemState::Active);
}

#[test]
fn lending_sla_timer_fires_and_enables_the_escalation() {
    // pherolang#464 — `timer AssessmentSla { after "PT72H"; }` arms when the
    // assessment stage activates; firing it occurs the listener, whose
    // `occur` enables the escalation task.
    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("tests/conformance/cmmn/lending.case.json", executor);
    let (mut case, _) = engine.start(CaseId::new("loan_2"), t(0)).expect("start");
    activate(&engine, &mut case, "Intake", t(1));
    activate(&engine, &mut case, "VerifyBorrower", t(2));
    complete_item(&engine, &mut case, "VerifyBorrower", t(3));
    activate(&engine, &mut case, "Assessment", t(4));
    assert_eq!(state_of(&case, "AssessmentSla"), PlanItemState::Available);
    assert_eq!(
        state_of(&case, "EscalateAssessment"),
        PlanItemState::Available
    );

    // Not due before 72 hours have passed; due after.
    assert!(engine.due_timers(&case, t(5)).is_empty());
    let later = t(4) + chrono::Duration::hours(72);
    let due = engine.due_timers(&case, later);
    assert_eq!(due.len(), 1, "the SLA timer is armed: {due:?}");
    engine
        .apply(&mut case, CaseAction::TimerFired(due[0].0.clone()), later)
        .expect("fire the SLA timer");
    assert_eq!(state_of(&case, "AssessmentSla"), PlanItemState::Completed);
    assert_eq!(
        state_of(&case, "EscalateAssessment"),
        PlanItemState::Enabled
    );
}

/// The pherolang#504 repro: a domain whose agreement is attached to the
/// case after it starts, so its case-file item is optional (`[0..1]`).
const ONBOARDING_MOX: &str = "package onboarding

enum WorkRelationshipStatus {
    Pending = 0
    Active = 1
}

enum AgreementStatusKind {
    Draft = 0
    Sent = 1
    Signed = 2
}

class Worker {
    id readonly String workerId
    WorkRelationshipStatus status
}

class EmploymentAgreement {
    id readonly String agreementId
    AgreementStatusKind agreementStatus
}
";

const ONBOARDING_CMMN: &str = r#"import "onboarding.mox"

case Onboarding {
    case_file {
        Worker[1..1] worker;
        EmploymentAgreement[0..1] agreement;
    }
    stage PreStart {
        milestone WorkerActive {
            entry on worker.update when (worker.status == WorkRelationshipStatus.Active);
        }
        milestone AgreementSigned {
            entry on agreement.create, agreement.update when ((agreement?.agreementStatus ?: AgreementStatusKind.Draft) == AgreementStatusKind.Signed);
        }
    }
}
"#;

/// Compiles the onboarding repro the way the CLI does and lowers it.
fn onboarding_json() -> String {
    let domain = [("onboarding.mox".to_string(), ONBOARDING_MOX.to_string())];
    let compilation = phero_driver::compile_cmmn_str(
        "onboarding.cmmn",
        ONBOARDING_CMMN,
        &phero_driver::CompileInputs::from_domains(&domain),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "the onboarding case must compile clean: {:?}",
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| &diagnostic.message)
            .collect::<Vec<_>>()
    );
    let model = compilation.model.expect("case artifact");
    let definitions =
        phero_backend_cmmn::generate(&model, compilation.domains_model.as_ref().expect("domains"))
            .expect("an optional item's feature test lowers to FEEL");
    definitions[0].json.clone()
}

#[test]
fn an_optional_case_file_items_feature_is_testable_through_the_engine() {
    // pherolang#504: `?.` + `?:` type-check against the optional item and
    // lower to FEEL; enum literals lower to the literal-name string the
    // case file holds.
    let json = onboarding_json();
    assert!(
        json.contains(
            r#""source": "(if agreement.agreementStatus = null then \"Draft\" else agreement.agreementStatus) = \"Signed\"""#
        ),
        "the coalesced optional test lowers to a FEEL null test: {json}"
    );
    assert!(
        json.contains(r#""source": "worker.status = \"Active\"""#),
        "an enum literal lowers to its literal-name string: {json}"
    );

    let def = cmmn_json::deserialize_case_definition(&json).expect("the engine accepts the case");
    let engine = CaseEngine::new(def).expect("engine");
    let (mut case, _) = engine.start(CaseId::new("onboard_1"), t(0)).expect("start");
    activate(&engine, &mut case, "PreStart", t(1));
    let apply = |engine: &CaseEngine, case: &mut CaseInstance, action, at| {
        engine.apply(case, action, at).expect("case-file action");
    };

    // The worker is seeded pending, then activated: the required item's
    // enum test sees the literal-name string.
    apply(
        &engine,
        &mut case,
        CaseAction::CaseFileCreate(
            CaseFileItemId::new("worker"),
            Some(json!({"workerId": "W-1", "status": "Pending"})),
        ),
        t(2),
    );
    apply(
        &engine,
        &mut case,
        CaseAction::CaseFileUpdate(
            CaseFileItemId::new("worker"),
            Some(json!({"workerId": "W-1", "status": "Active"})),
        ),
        t(3),
    );
    assert_eq!(state_of(&case, "WorkerActive"), PlanItemState::Completed);

    // The agreement is attached after the case started, as a draft: the
    // milestone keeps waiting.
    apply(
        &engine,
        &mut case,
        CaseAction::CaseFileCreate(
            CaseFileItemId::new("agreement"),
            Some(json!({"agreementId": "A-1", "agreementStatus": "Draft"})),
        ),
        t(4),
    );
    assert_eq!(state_of(&case, "AgreementSigned"), PlanItemState::Available);

    // Signing it occurs the milestone.
    apply(
        &engine,
        &mut case,
        CaseAction::CaseFileUpdate(
            CaseFileItemId::new("agreement"),
            Some(json!({"agreementId": "A-1", "agreementStatus": "Signed"})),
        ),
        t(5),
    );
    assert_eq!(state_of(&case, "AgreementSigned"), PlanItemState::Completed);
}
