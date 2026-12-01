//! Case triggers in and out (CM2 pherolang#426, CM4 pherolang#428).
//!
//! **In** — a case-file item typed by an aggregate root holds it by
//! identity; an on-part over it may name a **machine transition** of its
//! design (`on ticket.approve`) or a **domain event** an operation of its
//! module emits (`on ticket.TicketApproved`, through `emittedRefs`); `when`
//! guards read the machine state, enum-closed. A non-root member warns.
//!
//! **Out** — a milestone or the case outcome `emits` resolved `.evt` events
//! (EV1 identity, the EV3 outbox contract), and every bare `.evt` on-part
//! is a declared case subscription the union pass checks for a channel.

use phero_driver::{compile_cmmn_str, compile_ddd_str, compile_evt_str, CompileInputs};
use phero_ir::cmmn::{CmmnModel, OnPart};

const DOMAIN: &str = r#"package nz.example.desk

enum TicketState {
    Open as "open" = 0
    Approved as "approved" = 1
    Closed as "closed" = 2
}

class Ticket {
    id readonly String ticketNo
    TicketState state
    contains Note[] notes opposite ticket
}

class Note {
    container Ticket ticket opposite notes
    String text
}

class Queue {
    id readonly String code
}
"#;

const EVENTS: &str = r#"import "desk.mox"

event TicketApproved version "1.0.0" {
    ticketNo: String;
}

event TicketClosed version "1.0.0" {
    ticketNo: String;
}

event Unrouted version "1.0.0" {
    ticketNo: String;
}

channel tickets {
    publishes TicketApproved;
    publishes TicketClosed;
}
"#;

const DESIGN: &str = r#"import "desk.mox";
import "desk.evt";

application Desk {
    base nz.example.desk
    module desk {
        service TicketService {
            inject TicketRepository;
            boolean approve(String ticketNo) emits TicketApproved;
            autoApprove => TicketRepository.save emits TicketApproved;
        }
        service QueueService {
            inject QueueRepository;
            boolean purge(String ticketNo) emits TicketClosed;
        }
        entity Ticket root
            repository TicketRepository {
                findById;
                save;
            }
            machine state: TicketState {
                initial Open;
                Open -> Approved via approve;
                Approved -> Closed via close;
                terminal Closed;
            }
        entity Note
        entity Queue root
            repository QueueRepository {
                findById;
                save;
            }
    }
}
"#;

const CASE: &str = r#"import "desk.mox"
import "desk.evt"
import "desk.ddd" as desk

case Desk {
    emits TicketClosed;
    case_file {
        Ticket[1..1] ticket;
    }
    task Review {
        entry on ticket.approve;
    }
    task Notify {
        entry on ticket.TicketApproved;
    }
    task Escalate {
        entry on Unrouted;
    }
    milestone Settled {
        entry on Review.complete when (ticket.state == TicketState.Approved);
        emits TicketApproved;
    }
}
"#;

fn domains() -> Vec<(String, String)> {
    vec![("desk.mox".to_string(), DOMAIN.to_string())]
}

fn events() -> phero_ir::events::EventModel {
    let compiled = compile_evt_str("desk.evt", EVENTS, &CompileInputs::from_domains(&domains()));
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    compiled.model.expect("events")
}

fn design() -> phero_ir::ddd::DddModel {
    design_from(DESIGN)
}

fn design_from(source: &str) -> phero_ir::ddd::DddModel {
    let compiled = compile_ddd_str(
        "desk.ddd",
        source,
        &CompileInputs::from_domains(&domains()).with_events([("desk.evt".to_string(), events())]),
    );
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    compiled.model.expect("design")
}

fn compile(case: &str) -> phero_driver::CmmnCompilation {
    compile_with(case, design())
}

fn compile_with(case: &str, design: phero_ir::ddd::DddModel) -> phero_driver::CmmnCompilation {
    compile_cmmn_str(
        "desk.cmmn",
        case,
        &CompileInputs::from_domains(&domains())
            .with_designs([("desk.ddd".to_string(), design)])
            .with_events([("desk.evt".to_string(), events())]),
    )
}

fn model(case: &str) -> CmmnModel {
    let compiled = compile(case);
    assert!(
        compiled
            .diagnostics
            .iter()
            .all(|(_, diagnostic)| !diagnostic.is_error()),
        "{:?}",
        compiled.diagnostics
    );
    compiled.model.expect("case artifact")
}

fn on_part<'a>(model: &'a CmmnModel, item: &str) -> &'a OnPart {
    &model.cases[0]
        .plan_items
        .iter()
        .find(|candidate| candidate.name == item)
        .expect("plan item")
        .entry[0]
        .on_parts[0]
}

#[test]
fn an_aggregate_root_item_is_held_by_identity() {
    let model = model(CASE);
    let design = model.cases[0].case_file[0].design.as_ref().expect("design");
    assert!(design.by_identity);
    assert_eq!(design.aggregate_root, Some(true));
}

#[test]
fn an_on_part_names_a_machine_transition_of_the_referenced_aggregate() {
    let model = model(CASE);
    assert_eq!(
        on_part(&model, "Review"),
        &OnPart::Transition {
            item: "ticket".to_string(),
            trigger: "approve".to_string(),
            machine: "state".to_string(),
            from: vec!["Open".to_string()],
            to: "Approved".to_string(),
            // `approve` is the only way into `Approved` (pherolang#452).
            sole_entry: true,
        }
    );
}

#[test]
fn a_transition_sharing_its_target_state_is_not_sole_entry() {
    // A second trigger into `Approved`: the state becoming `Approved` no
    // longer identifies `approve`, so the case file cannot observe it
    // (pherolang#452).
    let design = design_from(&DESIGN.replace(
        "                Approved -> Closed via close;\n",
        "                Approved -> Closed via close;\n                Open -> Approved via fastTrack;\n",
    ));
    let compiled = compile_with(CASE, design);
    let model = compiled.model.expect("case artifact");
    let OnPart::Transition { sole_entry, .. } = on_part(&model, "Review") else {
        panic!("a transition on-part");
    };
    assert!(!sole_entry);
}

#[test]
fn an_on_part_names_a_domain_event_an_operation_emits() {
    let model = model(CASE);
    let OnPart::DomainEvent {
        item,
        event,
        operations,
    } = on_part(&model, "Notify")
    else {
        panic!("a domain-event on-part");
    };
    assert_eq!(item, "ticket");
    assert_eq!(event.name, "TicketApproved");
    assert_eq!(event.contract.as_deref(), Some("desk.evt"));
    // Every operation acting on the aggregate that emits it, in declaration
    // order — the declared one (its service injects only the ticket
    // repository) and the delegation to it (pherolang#453).
    assert_eq!(
        operations,
        &["TicketService.approve", "TicketService.autoApprove"]
    );
}

#[test]
fn an_event_only_another_aggregate_emits_is_not_this_items_lifecycle() {
    // `QueueService.purge` emits `TicketClosed` on the `Queue` aggregate of
    // the same module: watching it on `ticket` is the closed-vocabulary
    // E0615, and the did-you-mean vocabulary is the narrowed one
    // (pherolang#453).
    let compiled = compile(&CASE.replace("ticket.TicketApproved", "ticket.TicketClosed"));
    let (_, diagnostic) = compiled
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.starts_with("E0615"))
        .expect("E0615");
    assert_eq!(
        diagnostic.message,
        "E0615 unknown transition 'TicketClosed' on case-file item 'ticket' in case 'Desk'"
    );
    assert_ne!(
        diagnostic.help.as_deref(),
        Some("did you mean 'TicketClosed'?")
    );
}

#[test]
fn an_unknown_lifecycle_word_is_a_closed_vocabulary_error_with_did_you_mean() {
    let compiled = compile(&CASE.replace("ticket.approve", "ticket.aprove"));
    let (_, diagnostic) = compiled
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.starts_with("E0615"))
        .expect("E0615");
    assert_eq!(
        diagnostic.message,
        "E0615 unknown transition 'aprove' on case-file item 'ticket' in case 'Desk'"
    );
    assert_eq!(diagnostic.help.as_deref(), Some("did you mean 'approve'?"));
}

#[test]
fn a_guard_reads_the_machine_state_enum_closed() {
    let compiled = compile(&CASE.replace("TicketState.Approved", "TicketState.Approve"));
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|(_, diagnostic)| diagnostic.is_error() && diagnostic.message.contains("Approve")),
        "an unknown enum member in a guard is an error: {:?}",
        compiled.diagnostics
    );
}

#[test]
fn a_non_root_member_item_warns_and_stays_by_value() {
    let source = CASE.replace(
        "        Ticket[1..1] ticket;\n",
        "        Ticket[1..1] ticket;\n        Note[0..1] note;\n",
    );
    let compiled = compile(&source);
    let warning = compiled
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.starts_with("E0628"))
        .expect("E0628");
    assert!(!warning.1.is_error());
    assert_eq!(
        warning.1.message,
        "E0628 case-file item 'note' in case 'Desk' holds a non-root aggregate member; hold its \
         aggregate root 'Ticket' instead"
    );
    let model = compiled.model.expect("a warning keeps the artifact");
    assert!(
        !model.cases[0].case_file[1]
            .design
            .as_ref()
            .expect("design")
            .by_identity
    );
}

#[test]
fn milestones_and_the_case_emit_with_the_outbox_contract() {
    let model = model(CASE);
    let case = &model.cases[0];
    assert_eq!(case.emits[0].name, "TicketClosed");
    assert_eq!(case.emits[0].contract.as_deref(), Some("desk.evt"));
    let settled = case
        .plan_items
        .iter()
        .find(|item| item.name == "Settled")
        .expect("Settled");
    assert_eq!(settled.emits[0].name, "TicketApproved");
    assert_eq!(
        case.emission,
        Some(phero_ir::ddd::EmissionContract::outbox())
    );
}

#[test]
fn emits_outside_a_milestone_is_e0629_and_an_unknown_event_e0630() {
    let compiled = compile(&CASE.replace(
        "    task Review {\n",
        "    task Review {\n        emits TicketApproved;\n",
    ));
    assert!(compiled
        .diagnostics
        .iter()
        .any(|(_, diagnostic)| diagnostic.message
            == "E0629 plan item 'Review' in case 'Desk' cannot emit events"));
    let compiled = compile(&CASE.replace("emits TicketClosed;", "emits TicketVanished;"));
    assert!(compiled
        .diagnostics
        .iter()
        .any(|(_, diagnostic)| diagnostic.message
            == "E0630 unknown event 'TicketVanished' emitted by the case in case 'Desk'"));
}

#[test]
fn a_bare_event_on_part_is_a_declared_subscription() {
    let model = model(CASE);
    let subscriptions = &model.cases[0].subscriptions;
    assert_eq!(subscriptions.len(), 1);
    assert_eq!(subscriptions[0].event.name, "Unrouted");
    assert_eq!(subscriptions[0].event.contract.as_deref(), Some("desk.evt"));
    assert_eq!(subscriptions[0].items, ["Escalate"]);
}

#[test]
fn a_subscription_no_channel_publishes_is_x0018_and_lifecycle_on_parts_x0016() {
    let model = model(CASE);
    let diagnostics = phero_driver::check_integrity(
        &[],
        &[],
        &[("desk.evt".to_string(), events())],
        &[],
        &[],
        &[("desk.cmmn".to_string(), model)],
    );
    let messages: Vec<&str> = diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.as_str())
        .collect();
    assert!(
        messages.contains(
            &"X0018 case 'Desk' subscribes to event 'Unrouted', which no channel publishes"
        ),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|message| message.starts_with("X0016")
            && message.contains("the aggregate lifecycle 'ticket.TicketApproved'")),
        "{messages:?}"
    );
    // `ticket.approve` is the only way into `Approved`: the reference
    // lowering observes it through the case file, so it is not warned
    // (pherolang#452).
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("'ticket.approve'")),
        "{messages:?}"
    );
}

/// pherolang#463 — `start on <item>.<trigger>;` resolves like a criterion
/// on-part over a by-identity aggregate root: `create`, a machine trigger,
/// or an emitted domain event.
#[test]
fn a_start_trigger_resolves_over_the_by_identity_aggregate() {
    use phero_ir::cmmn::{CaseFileTransition, CaseStart};
    let start = |trigger: &str| {
        model(&CASE.replace(
            "    emits TicketClosed;\n",
            &format!("    emits TicketClosed;\n    start on ticket.{trigger};\n"),
        ))
        .cases[0]
            .start
            .clone()
            .expect("start trigger")
    };
    assert_eq!(
        start("create"),
        CaseStart {
            item: "ticket".to_string(),
            on: OnPart::CaseFile {
                item: "ticket".to_string(),
                transition: CaseFileTransition::Create,
            },
        }
    );
    assert!(matches!(start("approve").on, OnPart::Transition { .. }));
    assert!(matches!(
        start("TicketApproved").on,
        OnPart::DomainEvent { .. }
    ));
}

/// E0631 — an in-case transition, an unknown word, a non-file item, or a
/// by-value item cannot start a case.
#[test]
fn an_invalid_start_trigger_is_e0631() {
    for (trigger, help) in [
        (
            "ticket.update",
            Some("'ticket' starts a case on: TicketApproved, approve, close, create"),
        ),
        ("ticket.aprove", Some("did you mean 'approve'?")),
        ("Review.complete", None),
        ("ticket", None),
    ] {
        let compiled = compile(&CASE.replace(
            "    emits TicketClosed;\n",
            &format!("    emits TicketClosed;\n    start on {trigger};\n"),
        ));
        let (_, diagnostic) = compiled
            .diagnostics
            .iter()
            .find(|(_, diagnostic)| diagnostic.message.starts_with("E0631"))
            .unwrap_or_else(|| panic!("E0631 for {trigger}: {:?}", compiled.diagnostics));
        assert_eq!(
            diagnostic.message,
            format!("E0631 invalid start trigger '{trigger}' on case 'Desk'")
        );
        if let Some(help) = help {
            assert_eq!(diagnostic.help.as_deref(), Some(help));
        }
        assert!(compiled.model.is_none());
    }
}
