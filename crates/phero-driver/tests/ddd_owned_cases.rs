//! Owned cases (CM1, issue pherolang#425, ADR 0014): a `.ddd` module owns
//! `.cmmn` cases through a `case "<path>";` member, compiled inside the
//! design with the application's own designs in scope. The case's
//! `import "<root>.ddd" as <alias>` binds the alias to the application being
//! compiled, never a recompile — the import cycle is broken by construction.
//!
//! The golden (`tests/conformance/ddd/owned-cases.ddd.json`) pins the wire
//! shape: `modules[].cases[]` with `source` plus the case-artifact shape and
//! its resolved companions. Regenerate with
//! `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test ddd_owned_cases`.

use std::path::Path;

use phero_driver::{compile_ddd_app_str, compile_ddd_str, CompileInputs, DddFragment};

const DOMAIN: &str = r#"package nz.example.desk

class Ticket {
    id readonly String ticketNo
    int refundCents
    contains Note[] notes opposite ticket
}

class Note {
    container Ticket ticket opposite notes
    String text
}

class Decision {
    readonly String decisionId
    readonly boolean approved
}
"#;

const ACTORS: &str = r#"import "desk.mox"

actors Desk {
    actor Agent
    actor Finance

    capability RaiseRefund on Ticket

    grant Agent {
        permit RaiseRefund
    }
}
"#;

const DESIGN: &str = r#"import "desk.mox";

application Desk {
    base nz.example.desk
    module desk {
        service TicketService {
            inject TicketRepository;
            boolean raiseRefund(String ticketNo, int cents) capability RaiseRefund;
        }
        entity Ticket root repository TicketRepository {
            findById;
            save;
        }
        value Decision
        case "refund.cmmn";
    }
}
"#;

const CASE: &str = r#"import "desk.mox"
import "desk.actor"
import "desk.ddd" as desk

/// The refund work around one ticket.
case Refund {
    roles {
        role triage as Agent;
        role finance as Finance;
    }
    case_file {
        Ticket[1..1] ticket;
        Decision[0..1] decision;
    }
    stage Assessment {
        entry on ticket.create;
        task Review {
            performer: triage;
        }
        service Raise {
            execute desk.TicketService.raiseRefund;
            entry on Review.complete when (decision == null);
            required;
        }
    }
}
"#;

fn actor_model() -> phero_ir::ActorModel {
    let compiled = phero_driver::compile_actors_str(
        "desk.actor",
        ACTORS,
        &CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())]),
    );
    assert!(
        compiled.diagnostics.is_empty(),
        "actors: {:?}",
        compiled.diagnostics
    );
    compiled.model.expect("actor model")
}

fn inputs(case: &str) -> CompileInputs {
    CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())])
        .with_actors([("desk.actor".to_string(), actor_model())])
        .with_cases([("refund.cmmn".to_string(), case.to_string())])
}

/// The diagnostics a fixture must not produce: everything but the E0635
/// warning (pherolang#465) — the fixture's `raiseRefund` is a design-first
/// abstract operation, which the owned case's `execute` flags.
fn messages(compiled: &phero_driver::DddCompilation) -> Vec<String> {
    compiled
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| !abstract_operation_warning(diagnostic))
        .map(|(path, diagnostic)| format!("{path}: {}", diagnostic.message))
        .collect()
}

fn abstract_operation_warning(diagnostic: &phero_driver::Diagnostic) -> bool {
    !diagnostic.is_error() && diagnostic.message.starts_with("E0635 ")
}

#[test]
fn an_owned_case_compiles_inside_its_design_and_matches_the_golden() {
    let compiled = compile_ddd_str("desk.ddd", DESIGN, &inputs(CASE));
    assert!(messages(&compiled).is_empty(), "{:?}", messages(&compiled));
    let model = compiled.model.expect("design artifact");
    let module = &model.modules[0];
    assert_eq!(module.cases.len(), 1);
    let owned = &module.cases[0];
    assert_eq!(owned.source, "refund.cmmn");
    assert_eq!(owned.case.name, "Refund");

    let json = model.to_json_pretty().expect("serialize");
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/ddd/owned-cases.ddd.json");
    if std::env::var_os("PHERO_UPDATE_FIXTURES").is_some() {
        std::fs::write(&golden, format!("{json}\n")).expect("write golden");
    }
    let expected = std::fs::read_to_string(&golden).expect("golden");
    assert_eq!(format!("{json}\n"), expected, "owned-case golden drifted");
    let reparsed = phero_ir::ddd::DddModel::from_json(&expected).expect("round-trip");
    assert_eq!(reparsed, model);
}

#[test]
fn the_companions_resolve_inside_the_owning_application() {
    let model = compile_ddd_str("desk.ddd", DESIGN, &inputs(CASE))
        .model
        .expect("design artifact");
    let case = &model.modules[0].cases[0].case;
    let raise = case
        .plan_items
        .iter()
        .find(|item| item.name == "Raise")
        .expect("Raise");
    let phero_ir::cmmn::PlanItemKind::Service(service) = &raise.kind else {
        panic!("Raise is a service task");
    };
    let resolved = service.execute_ref.as_ref().expect("executeRef");
    assert_eq!(resolved.service, "Desk.desk.TicketService");
    assert_eq!(resolved.module, "desk");
    assert_eq!(resolved.operation, "raiseRefund");

    let triage = &case.roles[0];
    let actor = triage.actor_ref.as_ref().expect("actorRef");
    assert_eq!(
        (actor.name.as_str(), actor.declared_in.as_str()),
        ("Agent", "Desk")
    );

    let ticket = case.case_file[0].design.as_ref().expect("ticket design");
    assert_eq!(ticket.module, "desk");
    assert_eq!(ticket.stereotype, phero_ir::ddd::Stereotype::Entity);
    assert_eq!(ticket.aggregate_root, Some(true));
    let decision = case.case_file[1].design.as_ref().expect("decision design");
    assert_eq!(decision.stereotype, phero_ir::ddd::Stereotype::Value);
}

#[test]
fn a_case_less_design_is_byte_identical() {
    let without = DESIGN.replace("        case \"refund.cmmn\";\n", "");
    // The same bundle minus the case bucket: the bucket alone changes
    // nothing for a design that owns no case.
    let plain = compile_ddd_str(
        "desk.ddd",
        &without,
        &CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())])
            .with_actors([("desk.actor".to_string(), actor_model())]),
    );
    let with_bucket = compile_ddd_str("desk.ddd", &without, &inputs(CASE));
    let plain = plain.model.expect("plain").to_json_pretty().expect("json");
    let with_bucket = with_bucket
        .model
        .expect("bucket")
        .to_json_pretty()
        .expect("json");
    assert_eq!(plain, with_bucket);
    assert!(!plain.contains("\"cases\""));
}

#[test]
fn an_unprovided_case_file_is_e0417_at_the_member() {
    let compiled = compile_ddd_str(
        "desk.ddd",
        DESIGN,
        &CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())]),
    );
    assert!(compiled.model.is_none());
    let (path, diagnostic) = compiled
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.starts_with("E0417"))
        .expect("E0417");
    assert_eq!(path, "desk.ddd");
    let span = diagnostic.span.expect("span");
    assert_eq!(&DESIGN[span.start..span.end], "case \"refund.cmmn\";");
}

#[test]
fn importing_a_case_file_is_e0418() {
    let design = DESIGN.replace(
        "import \"desk.mox\";\n",
        "import \"desk.mox\";\nimport \"refund.cmmn\";\n",
    );
    let compiled = compile_ddd_str("desk.ddd", &design, &inputs(CASE));
    assert!(compiled.model.is_none());
    assert!(
        messages(&compiled)
            .iter()
            .any(|message| message.contains("E0418 case file \"refund.cmmn\" cannot be imported")),
        "{:?}",
        messages(&compiled)
    );
}

#[test]
fn a_case_error_discards_the_design_artifact_and_is_tagged_with_the_case_path() {
    let broken = CASE.replace("raiseRefund;", "vanish;");
    let compiled = compile_ddd_str("desk.ddd", DESIGN, &inputs(&broken));
    assert!(compiled.model.is_none());
    let tagged: Vec<&str> = compiled
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.message.starts_with("E0611"))
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(tagged, ["refund.cmmn"], "{:?}", messages(&compiled));
}

#[test]
fn the_case_still_compiles_standalone_against_the_precompiled_design() {
    // The same case source is a standalone `.cmmn` too: its alias binds the
    // pre-compiled design from the bucket (the existing contract), and the
    // companions fill from it the same way.
    let without = DESIGN.replace("        case \"refund.cmmn\";\n", "");
    let design = compile_ddd_str(
        "desk.ddd",
        &without,
        &CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())]),
    )
    .model
    .expect("design");
    let compiled = phero_driver::compile_cmmn_str(
        "refund.cmmn",
        CASE,
        &CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())])
            .with_designs([("desk.ddd".to_string(), design)])
            .with_actors([("desk.actor".to_string(), actor_model())]),
    );
    assert!(
        compiled
            .diagnostics
            .iter()
            .all(|(_, diagnostic)| abstract_operation_warning(diagnostic)),
        "{:?}",
        compiled.diagnostics
    );
    let model = compiled.model.expect("case artifact");
    let owned = compile_ddd_str("desk.ddd", DESIGN, &inputs(CASE))
        .model
        .expect("owned");
    assert_eq!(model.cases[0], owned.modules[0].cases[0].case);
}

#[test]
fn a_fragment_owns_a_case_relative_to_itself() {
    let root = r#"import "desk.mox";
import "parts/extra.ddd";

application Desk {
    base nz.example.desk
    module desk {
        service TicketService {
            inject TicketRepository;
            boolean raiseRefund(String ticketNo, int cents) capability RaiseRefund;
        }
        entity Ticket root repository TicketRepository {
            findById;
            save;
        }
        value Decision
    }
}
"#;
    let fragment = r#"module desk {
    case "refund.cmmn";
}
"#;
    // The case sits next to the fragment, and imports the root relative to
    // itself.
    let case = CASE
        .replace("import \"desk.mox\"", "import \"../desk.mox\"")
        .replace("import \"desk.actor\"", "import \"../desk.actor\"")
        .replace(
            "import \"desk.ddd\" as desk",
            "import \"../desk.ddd\" as desk",
        );
    let inputs = CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())])
        .with_actors([("desk.actor".to_string(), actor_model())])
        .with_cases([("parts/refund.cmmn".to_string(), case)]);
    let compiled = compile_ddd_app_str(
        "desk.ddd",
        root,
        &[DddFragment {
            path: "parts/extra.ddd".to_string(),
            source: fragment.to_string(),
        }],
        &inputs,
    );
    assert!(messages(&compiled).is_empty(), "{:?}", messages(&compiled));
    let model = compiled.model.expect("artifact");
    assert_eq!(model.modules[0].cases[0].source, "refund.cmmn");

    // An unprovided fragment case is reported in the fragment's own
    // coordinates.
    let missing = compile_ddd_app_str(
        "desk.ddd",
        root,
        &[DddFragment {
            path: "parts/extra.ddd".to_string(),
            source: fragment.to_string(),
        }],
        &CompileInputs::from_domains(&[("desk.mox".to_string(), DOMAIN.to_string())]),
    );
    let (path, diagnostic) = missing
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.starts_with("E0417"))
        .expect("E0417");
    assert_eq!(path, "parts/extra.ddd");
    let span = diagnostic.span.expect("span");
    assert_eq!(&fragment[span.start..span.end], "case \"refund.cmmn\";");
}
