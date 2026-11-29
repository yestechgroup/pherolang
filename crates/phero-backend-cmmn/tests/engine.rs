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
use cmmn_engine::{CaseAction, CaseEngine, TaskExecutionError, TaskExecutor, TaskRequest, TaskResult};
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
    assert_eq!(found, listed, "GOLDENS must list every committed .case.json");
}

/// Answers every composed (`Process`) task as completed with no outputs,
/// recording the `process_ref` it was asked to run — the executor seam the
/// backend keys service and decision tasks on.
#[derive(Debug, Default)]
struct RecordingExecutor {
    calls: Mutex<Vec<String>>,
}

impl TaskExecutor for RecordingExecutor {
    fn execute(&self, request: &TaskRequest) -> Result<TaskResult, TaskExecutionError> {
        self.calls
            .lock()
            .expect("executor lock")
            .push(request.reference.clone().unwrap_or_default());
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

fn start_item(engine: &CaseEngine, case: &mut CaseInstance, name: &str, at: DateTime<Utc>) {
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

fn is_open(state: PlanItemState) -> bool {
    matches!(state, PlanItemState::Enabled | PlanItemState::Active)
}

#[test]
fn support_refund_desk_runs_triage_then_the_designed_service() {
    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("examples/artifacts/support.case.json", executor.clone());
    let (mut case, _) = engine.start(CaseId::new("refund_1"), t(0)).expect("start");

    // The stage waits on the ticket's creation (`entry on ticket.create`).
    assert_eq!(state_of(&case, "ReviewTicket"), PlanItemState::Available);
    engine
        .apply(
            &mut case,
            CaseAction::CaseFileCreate(
                CaseFileItemId::new("ticket"),
                Some(json!({"ticketId": "T-1"})),
            ),
            t(1),
        )
        .expect("create ticket");
    assert!(
        is_open(state_of(&case, "ReviewTicket")),
        "triage opens once the ticket exists: {:?}",
        state_of(&case, "ReviewTicket")
    );
    assert!(executor.calls.lock().expect("lock").is_empty());

    // Triage completes; the designed service is the next automated step,
    // keyed by its `execute` binding.
    if state_of(&case, "ReviewTicket") == PlanItemState::Enabled {
        start_item(&engine, &mut case, "ReviewTicket", t(2));
    }
    complete_item(&engine, &mut case, "ReviewTicket", t(3));
    if state_of(&case, "AssessRefund") == PlanItemState::Enabled {
        start_item(&engine, &mut case, "AssessRefund", t(4));
    }
    let calls = executor.calls.lock().expect("lock").clone();
    assert_eq!(
        calls.first().map(String::as_str),
        Some("support.TicketService.raiseRefund"),
        "the service task runs through the executor seam: {calls:?}"
    );
    assert_eq!(state_of(&case, "AssessRefund"), PlanItemState::Completed);
}

#[test]
fn lending_case_reaches_assessment_after_intake() {
    let executor = Arc::new(RecordingExecutor::default());
    let engine = engine("tests/conformance/cmmn/lending.case.json", executor);
    let (mut case, _) = engine.start(CaseId::new("loan_1"), t(0)).expect("start");

    if state_of(&case, "VerifyBorrower") == PlanItemState::Enabled {
        start_item(&engine, &mut case, "VerifyBorrower", t(1));
    }
    assert_eq!(state_of(&case, "VerifyBorrower"), PlanItemState::Active);
    complete_item(&engine, &mut case, "VerifyBorrower", t(2));

    // `ApplicationReady` occurs on intake, which opens the assessment.
    assert_eq!(state_of(&case, "ApplicationReady"), PlanItemState::Completed);
    assert!(
        is_open(state_of(&case, "CreditAssessment")),
        "the assessment opens on ApplicationReady: {:?}",
        state_of(&case, "CreditAssessment")
    );
}
