//! Tests for the `.cmmn` → cmmn-rs backend: the FEEL translation subset,
//! the full conformance lowering (golden), and the named generate-time
//! rejections (the honest gaps).

use phero_backend_cmmn::{generate, GenerateError};
use phero_ir::cmmn::CmmnModel;
use phero_ir::Model;

/// Compiles the lending domain and loads the conformance case artifact —
/// the backend consumes **only** these two (the artifact is read through
/// `from_json`, never from the driver's in-memory model).
fn conformance_inputs() -> (CmmnModel, Model) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let artifact = std::fs::read_to_string(root.join("tests/conformance/cmmn/lending.cmmn.json"))
        .expect("conformance case artifact");
    let model = CmmnModel::from_json(&artifact).expect("deserialize artifact");

    let domain_source =
        std::fs::read_to_string(root.join("tests/conformance/cmmn/lending.mox")).expect("domain");
    let compilation = phero_driver::compile_str(
        "tests/conformance/cmmn/lending.mox",
        &domain_source,
        &phero_driver::DomainImports::default(),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "the lending domain must compile clean: {:?}",
        compilation.diagnostics
    );
    (model, compilation.model.expect("domain artifact"))
}

// --- the conformance lowering --------------------------------------------------

#[test]
fn conformance_case_lowers_to_the_golden_definition() {
    let (model, domains) = conformance_inputs();
    let definitions = generate(&model, &domains).expect("generate");
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].case, "CommercialLoan");

    let golden_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/conformance/cmmn/lending.case.json");
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::write(&golden_path, &definitions[0].json).unwrap();
        eprintln!("updated {}", golden_path.display());
        return;
    }
    let expected = std::fs::read_to_string(&golden_path).expect("golden case definition");
    assert_eq!(definitions[0].json, expected);
}

// --- the FEEL translation --------------------------------------------------------

#[test]
fn the_when_condition_translates_to_feel() {
    let (model, domains) = conformance_inputs();
    let definitions = generate(&model, &domains).expect("generate");
    let json = &definitions[0].json;
    // `financials.size() > 0` → `count(financials) > 0`.
    assert!(
        json.contains(r#""source": "count(financials) > 0""#),
        "the size() algebra translates to FEEL count: {json}"
    );
}

#[test]
fn the_feel_subset_translates_expression_by_expression() {
    // One case per table row; every `when` lands in its own sentry.
    let (model, domains) = conformance_inputs();
    let mut model = model;
    let conditions = [
        (
            "financials.size() > 0 && financials.size() < 99",
            "count(financials) > 0 and count(financials) < 99",
        ),
        (
            "financials.size() == 0 || financials.sum() < 100",
            "count(financials) = 0 or sum(financials) < 100",
        ),
        ("!(financials.size() == 0)", "not (count(financials) = 0)"),
        (
            "if financials.size() == 0 { false } else { true }",
            "if count(financials) = 0 then false else true",
        ),
        ("case_file.financials.size() >= 1", "count(financials) >= 1"),
        // A case-file item against `null` is an absence test: the engine
        // surfaces an uncreated item as `{}` (pherolang#432).
        ("borrower == null", "borrower = {}"),
        ("null != case_file.borrower", "borrower != {}"),
        ("borrower.name == null", "borrower.name = null"),
    ];
    for (source, feel) in conditions {
        {
            let milestone = model.cases[0]
                .plan_items
                .iter_mut()
                .find(|item| item.name == "ApplicationReady")
                .expect("milestone");
            milestone.entry[0].when = Some(source.to_string());
        }
        let definitions = generate(&model, &domains).expect("generate");
        assert!(
            definitions[0]
                .json
                .contains(&format!("\"source\": \"{feel}\"")),
            "`{source}` must translate to `{feel}`, got:\n{}",
            definitions[0].json
        );
    }
}

// --- the named rejections --------------------------------------------------------

/// pherolang#452: a bare `.evt` on-part lowers to a `User` event listener
/// in the root stage (the signal), watched through its `occur`.
#[test]
fn an_event_on_part_lowers_to_a_user_event_listener() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    let milestone = case
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    milestone.entry[0].on_parts = vec![phero_ir::cmmn::OnPart::Event(
        "LoanApplicationSubmitted".into(),
    )];
    let generated = generate(&model, &domains).expect("lowers");
    let json: serde_json::Value = serde_json::from_str(&generated[0].json).expect("json");
    let listener = &json["plan_model"]["plan_items"]["signal_event_LoanApplicationSubmitted"];
    assert_eq!(
        listener["kind"],
        serde_json::json!({"EventListener": "User"})
    );
    assert_eq!(listener["name"], "event:LoanApplicationSubmitted");
    let root = json["plan_model"]["id"].as_str().expect("root id");
    assert!(
        json["plan_model"]["plan_items"][root]["kind"]["Stage"]["children"]
            .as_array()
            .expect("children")
            .contains(&serde_json::json!("signal_event_LoanApplicationSubmitted"))
    );
    assert_eq!(
        json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"]["on_parts"],
        serde_json::json!([{"PlanItem": {"source": "signal_event_LoanApplicationSubmitted", "event": "Occur"}}])
    );
}

/// pherolang#452: a user event listener occurs once per case, so a
/// repeating plan item watching a signal is the named rejection.
#[test]
fn a_signal_on_a_repeating_item_is_a_named_error() {
    let (mut model, domains) = conformance_inputs();
    let item = model.cases[0]
        .plan_items
        .iter_mut()
        .find(|item| {
            !item.entry.is_empty() && !matches!(item.kind, phero_ir::cmmn::PlanItemKind::Milestone)
        })
        .expect("a non-milestone item with an entry criterion");
    let name = item.name.clone();
    item.control = Some(phero_ir::cmmn::ControlRules {
        required: false,
        manual_activation: None,
        repetition: true,
    });
    item.entry[0].on_parts = vec![phero_ir::cmmn::OnPart::Event(
        "LoanApplicationSubmitted".into(),
    )];
    assert_eq!(
        generate(&model, &domains).expect_err("rejected"),
        GenerateError::RepeatedSignal {
            case: "CommercialLoan".into(),
            item: name,
            on_part: "LoanApplicationSubmitted".into(),
        }
    );
}

#[test]
fn a_plan_item_predicate_in_a_when_is_a_named_error() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    let milestone = case
        .plan_items
        .iter_mut()
        .find(|item| item.name == "AssessmentComplete")
        .expect("milestone");
    milestone.entry[0].when = Some("CreditAssessment.completed".to_string());
    let error = generate(&model, &domains).expect_err("generate must fail");
    assert_eq!(
        error,
        GenerateError::PlanItemPredicate {
            case: "CommercialLoan".into(),
            item: "AssessmentComplete".into(),
            reference: "CreditAssessment".into(),
        }
    );
}

#[test]
fn an_untranslatable_when_construct_is_a_named_error() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    let milestone = case
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    milestone.entry[0].when = Some("financials.any(f => f.totalAssets > 0)".to_string());
    let error = generate(&model, &domains).expect_err("generate must fail");
    assert!(
        matches!(error, GenerateError::Untranslatable { ref reason, .. } if reason.contains("any(...)")),
        "unexpected error: {error:?}"
    );
}

#[test]
fn a_free_function_call_is_a_named_error() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    let milestone = case
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    milestone.entry[0].when = Some("score(financials)".to_string());
    let error = generate(&model, &domains).expect_err("generate must fail");
    assert_eq!(
        error,
        GenerateError::Untranslatable {
            case: "CommercialLoan".into(),
            item: "ApplicationReady".into(),
            reason: "a free-function call".into(),
        }
    );
}

#[test]
fn auto_on_a_milestone_is_a_named_error() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    let milestone = case
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    milestone.control = Some(phero_ir::cmmn::ControlRules {
        required: false,
        manual_activation: Some(true),
        repetition: false,
    });
    let error = generate(&model, &domains).expect_err("generate must fail");
    assert_eq!(
        error,
        GenerateError::MilestoneAutoActivation {
            case: "CommercialLoan".into(),
            item: "ApplicationReady".into(),
        }
    );
}

#[test]
fn an_exotic_multiplicity_is_a_named_error() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    case.case_file[0].multiplicity = phero_ir::Multiplicity {
        lower: 2,
        upper: phero_ir::Upper::Finite(4),
    };
    let error = generate(&model, &domains).expect_err("generate must fail");
    assert_eq!(
        error,
        GenerateError::UnsupportedMultiplicity {
            case: "CommercialLoan".into(),
            item: "borrower".into(),
            lower: 2,
            upper: "4".into(),
        }
    );
}

// --- the discretionary planning shape --------------------------------------------

#[test]
fn a_discretionary_task_plans_through_a_table() {
    let (mut model, domains) = conformance_inputs();
    let case = &mut model.cases[0];
    // Make one existing task discretionary: it must leave its stage's
    // children and join a planning table attached to that stage.
    let task = case
        .plan_items
        .iter_mut()
        .find(|item| item.name == "CreditAssessment")
        .expect("task");
    task.planning = phero_ir::cmmn::PlanningMode::Manual;
    let definitions = generate(&model, &domains).expect("generate");
    let json = &definitions[0].json;
    assert!(
        json.contains(r#""definition_ref": "CreditAssessment""#),
        "the discretionary item is emitted: {json}"
    );
    assert!(
        json.contains(r#""planning_Assessment""#) && json.contains(r#""context""#),
        "a planning table attached to the Assessment stage is emitted"
    );
    // The stage's children exclude the discretionary task, but its other
    // children stay; the root stage never lists nested items.
    let stage = json
        .split(r#""Assessment": {"#)
        .nth(1)
        .expect("the Assessment plan item");
    let children_start = stage.find(r#""children""#).expect("children");
    let children = &stage[children_start..children_start + 120];
    assert!(
        !children.contains("CreditAssessment")
            && children.contains("ScoreApplication")
            && children.contains("AssessmentComplete"),
        "the stage keeps its non-discretionary children: {children}"
    );
}

/// CM2 (pherolang#426) + pherolang#452: an on-part watching the
/// referenced aggregate's lifecycle — a machine transition the case file
/// cannot observe, or an emitted domain event — lowers to a signal
/// listener; one listener per distinct signal, shared by its watchers.
#[test]
fn a_lifecycle_on_part_lowers_to_a_signal_listener() {
    let (mut model, domains) = conformance_inputs();
    let milestone = model.cases[0]
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    let transition = phero_ir::cmmn::OnPart::Transition {
        item: "borrower".to_string(),
        trigger: "verify".to_string(),
        machine: "status".to_string(),
        from: vec!["Pending".to_string()],
        to: "Verified".to_string(),
        sole_entry: false,
    };
    milestone.entry[0].on_parts = vec![
        transition.clone(),
        phero_ir::cmmn::OnPart::DomainEvent {
            item: "borrower".to_string(),
            event: phero_ir::ddd::EventRef::new("BorrowerVerified"),
            operations: Vec::new(),
        },
        transition,
    ];
    let generated = generate(&model, &domains).expect("lowers");
    let json: serde_json::Value = serde_json::from_str(&generated[0].json).expect("json");
    let items = &json["plan_model"]["plan_items"];
    assert_eq!(
        items["signal_transition_borrower_verify"]["name"],
        "transition:borrower.verify"
    );
    assert_eq!(
        items["signal_domainEvent_borrower_BorrowerVerified"]["name"],
        "domainEvent:borrower.BorrowerVerified"
    );
    assert_eq!(
        json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"]["on_parts"],
        serde_json::json!([
            {"PlanItem": {"source": "signal_transition_borrower_verify", "event": "Occur"}},
            {"PlanItem": {"source": "signal_domainEvent_borrower_BorrowerVerified", "event": "Occur"}},
            {"PlanItem": {"source": "signal_transition_borrower_verify", "event": "Occur"}},
        ])
    );
}

/// pherolang#452: a machine transition the case file can observe — the
/// trigger is the only way into its target state — lowers to a case-file
/// `Update` on-part plus the state test as the if-part, and-ed before the
/// criterion's own `when`.
#[test]
fn a_state_observed_transition_lowers_to_a_case_file_update_with_a_state_test() {
    let (mut model, domains) = conformance_inputs();
    let milestone = model.cases[0]
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    milestone.entry[0].on_parts = vec![phero_ir::cmmn::OnPart::Transition {
        item: "borrower".to_string(),
        trigger: "verify".to_string(),
        machine: "status".to_string(),
        from: vec!["Pending".to_string()],
        to: "Verified".to_string(),
        sole_entry: true,
    }];
    milestone.entry[0].when = Some("borrower != null".to_string());
    let generated = generate(&model, &domains).expect("lowers");
    let json: serde_json::Value = serde_json::from_str(&generated[0].json).expect("json");
    let sentry = &json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"];
    assert_eq!(
        sentry["on_parts"],
        serde_json::json!([{"CaseFileItem": {"source": "borrower", "transition": "Update"}}])
    );
    assert_eq!(
        sentry["if_part"]["source"],
        "(borrower.status = \"Verified\") and (borrower != {})"
    );

    // Beside another on-part the state test would gate that one too: the
    // transition is not observed, and lowers to a signal listener.
    let milestone = model.cases[0]
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone");
    milestone.entry[0]
        .on_parts
        .push(phero_ir::cmmn::OnPart::CaseFile {
            item: "borrower".to_string(),
            transition: phero_ir::cmmn::CaseFileTransition::Create,
        });
    let generated = generate(&model, &domains).expect("lowers");
    let json: serde_json::Value = serde_json::from_str(&generated[0].json).expect("json");
    assert_eq!(
        json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"]["on_parts"][0],
        serde_json::json!({"PlanItem": {"source": "signal_transition_borrower_verify", "event": "Occur"}})
    );
}

/// pherolang#464 — the conformance timer lowers to the engine's timer event
/// listener; `repeat` and year/month durations are named rejections.
#[test]
fn a_timer_lowers_to_a_timer_event_listener() {
    let (model, domains) = conformance_inputs();
    let json = &generate(&model, &domains).expect("generate")[0].json;
    let definition: serde_json::Value = serde_json::from_str(json).expect("json");
    assert_eq!(
        definition["plan_model"]["plan_items"]["AssessmentSla"]["kind"],
        serde_json::json!({"EventListener": {"Timer": {"duration_iso": "PT72H"}}})
    );

    fn timer(model: &mut CmmnModel) -> &mut phero_ir::cmmn::TimerDef {
        match &mut model.cases[0]
            .plan_items
            .iter_mut()
            .find(|item| item.name == "AssessmentSla")
            .expect("timer")
            .kind
        {
            phero_ir::cmmn::PlanItemKind::Timer(timer) => timer,
            other => panic!("not a timer: {other:?}"),
        }
    }
    let mut repeated = model.clone();
    timer(&mut repeated).repeat = Some(3);
    assert_eq!(
        generate(&repeated, &domains).expect_err("repeat is rejected"),
        GenerateError::TimerRepetition {
            case: "CommercialLoan".into(),
            item: "AssessmentSla".into(),
            count: 3,
        }
    );
    let mut monthly = model.clone();
    timer(&mut monthly).duration = "P1M".to_string();
    assert_eq!(
        generate(&monthly, &domains).expect_err("months are rejected"),
        GenerateError::TimerCalendarUnit {
            case: "CommercialLoan".into(),
            item: "AssessmentSla".into(),
            duration: "P1M".into(),
        }
    );
    // Minutes in the time part are a fixed length.
    let mut minutes = model;
    timer(&mut minutes).duration = "PT30M".to_string();
    assert!(generate(&minutes, &domains).is_ok());
}
