//! Tests for the `.cmmn` → cmmn-rs backend: the FEEL translation subset,
//! the full conformance lowering (golden), the external-trigger listener
//! bridge, and the named generate-time rejections (the honest gaps).

use phero_backend_cmmn::{
    external_listeners, generate, ExternalListener, ExternalTrigger, GenerateError,
};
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
        // A feature of an optional item (pherolang#504): `?.` is FEEL's own
        // null-propagating path, and `?:` an explicit null test.
        (r#"borrower?.name == "Acme""#, r#"borrower.name = \"Acme\""#),
        (
            r#"(borrower?.name ?: "") == "Acme""#,
            r#"(if borrower.name = null then \"\" else borrower.name) = \"Acme\""#,
        ),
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

/// The `ApplicationReady` milestone of the conformance case, mutable.
fn application_ready(model: &mut CmmnModel) -> &mut phero_ir::cmmn::PlanItem {
    model.cases[0]
        .plan_items
        .iter_mut()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone")
}

/// Generates the conformance case and checks the real engine accepts it
/// (parse + `CaseDefinition::validate`); returns the JSON value.
fn lowered(model: &CmmnModel, domains: &Model) -> serde_json::Value {
    let generated = generate(model, domains).expect("lowers");
    cmmn_json::deserialize_case_definition(&generated[0].json)
        .expect("the engine accepts the lowered definition");
    serde_json::from_str(&generated[0].json).expect("json")
}

/// A non-sole-entry machine transition (the case file cannot observe it).
fn borrower_verify() -> phero_ir::cmmn::OnPart {
    phero_ir::cmmn::OnPart::Transition {
        item: "borrower".to_string(),
        trigger: "verify".to_string(),
        machine: "status".to_string(),
        from: vec!["Pending".to_string()],
        to: "Verified".to_string(),
        sole_entry: false,
    }
}

// --- external triggers: host-raised listeners (pherolang#452) ---------------------

#[test]
fn an_event_on_part_lowers_to_a_host_raised_listener() {
    let (mut model, domains) = conformance_inputs();
    application_ready(&mut model).entry[0].on_parts = vec![phero_ir::cmmn::OnPart::Event(
        "LoanApplicationSubmitted".into(),
    )];
    let json = lowered(&model, &domains);
    let plan = &json["plan_model"];
    assert_eq!(
        plan["plan_items"]["on_event_LoanApplicationSubmitted"]["kind"],
        serde_json::json!({"EventListener": "User"})
    );
    assert!(
        plan["plan_items"]["CommercialLoan_plan"]["kind"]["Stage"]["children"]
            .as_array()
            .expect("root children")
            .contains(&serde_json::json!("on_event_LoanApplicationSubmitted"))
    );
    assert_eq!(
        plan["sentries"]["sentry_ApplicationReady_entry_0"]["on_parts"],
        serde_json::json!([{"PlanItem": {"source": "on_event_LoanApplicationSubmitted", "event": "Occur"}}])
    );
    assert_eq!(
        external_listeners(&model),
        vec![ExternalListener {
            case: "CommercialLoan".into(),
            listener: "on_event_LoanApplicationSubmitted".into(),
            trigger: ExternalTrigger::Event {
                name: "LoanApplicationSubmitted".into()
            },
        }]
    );
}

/// CM2 (pherolang#426) + pherolang#452: a machine transition the case file
/// cannot observe, and a domain event an operation emits, each lower to a
/// host-raised listener; the `when` stays the if-part.
#[test]
fn lifecycle_on_parts_lower_to_host_raised_listeners() {
    let (mut model, domains) = conformance_inputs();
    let milestone = application_ready(&mut model);
    milestone.entry[0].on_parts = vec![
        borrower_verify(),
        phero_ir::cmmn::OnPart::DomainEvent {
            item: "borrower".to_string(),
            event: phero_ir::ddd::EventRef::new("BorrowerVerified"),
            operations: vec!["BorrowerService.verify".to_string()],
        },
    ];
    milestone.entry[0].when = Some("borrower != null".to_string());
    let json = lowered(&model, &domains);
    let sentry = &json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"];
    assert_eq!(
        sentry["on_parts"],
        serde_json::json!([
            {"PlanItem": {"source": "on_transition_borrower_verify", "event": "Occur"}},
            {"PlanItem": {"source": "on_domain_event_borrower_BorrowerVerified", "event": "Occur"}},
        ])
    );
    assert_eq!(sentry["if_part"]["source"], "borrower != {}");
    assert_eq!(
        external_listeners(&model)
            .into_iter()
            .map(|listener| (listener.listener, listener.trigger))
            .collect::<Vec<_>>(),
        vec![
            (
                "on_transition_borrower_verify".to_string(),
                ExternalTrigger::Transition {
                    item: "borrower".into(),
                    trigger: "verify".into(),
                    machine: "status".into(),
                    to: "Verified".into(),
                }
            ),
            (
                "on_domain_event_borrower_BorrowerVerified".to_string(),
                ExternalTrigger::DomainEvent {
                    item: "borrower".into(),
                    event: "BorrowerVerified".into(),
                    operations: vec!["BorrowerService.verify".into()],
                }
            ),
        ]
    );
}

/// Two criteria watching one trigger share one listener.
#[test]
fn criteria_watching_one_trigger_share_its_listener() {
    let (mut model, domains) = conformance_inputs();
    let milestone = application_ready(&mut model);
    milestone.entry[0].on_parts = vec![borrower_verify()];
    let mut second = milestone.entry[0].clone();
    second.when = None;
    milestone.entry.push(second);
    let json = lowered(&model, &domains);
    for index in 0..2 {
        assert_eq!(
            json["plan_model"]["sentries"][format!("sentry_ApplicationReady_entry_{index}")]
                ["on_parts"][0]["PlanItem"]["source"],
            "on_transition_borrower_verify"
        );
    }
    assert_eq!(external_listeners(&model).len(), 1);
}

/// A listener id that clashes with a plan item is suffixed, in the lowering
/// and the wiring table alike.
#[test]
fn a_clashing_listener_id_is_suffixed() {
    let (mut model, domains) = conformance_inputs();
    application_ready(&mut model).entry[0].on_parts = vec![borrower_verify()];
    let mut clash = model.cases[0]
        .plan_items
        .iter()
        .find(|item| item.name == "ApplicationReady")
        .expect("milestone")
        .clone();
    clash.name = "on_transition_borrower_verify".to_string();
    clash.entry.clear();
    clash.exit.clear();
    model.cases[0].plan_items.push(clash);
    let json = lowered(&model, &domains);
    assert_eq!(
        json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"]["on_parts"][0]
            ["PlanItem"]["source"],
        "on_transition_borrower_verify_2"
    );
    assert_eq!(
        external_listeners(&model)[0].listener,
        "on_transition_borrower_verify_2"
    );
}

// --- the named rejections --------------------------------------------------------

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
    // transition is not observed, and lowers through its listener instead.
    application_ready(&mut model).entry[0]
        .on_parts
        .push(phero_ir::cmmn::OnPart::CaseFile {
            item: "borrower".to_string(),
            transition: phero_ir::cmmn::CaseFileTransition::Create,
        });
    let json = lowered(&model, &domains);
    let sentry = &json["plan_model"]["sentries"]["sentry_ApplicationReady_entry_0"];
    assert_eq!(
        sentry["on_parts"][0],
        serde_json::json!({"PlanItem": {"source": "on_transition_borrower_verify", "event": "Occur"}})
    );
    assert_eq!(sentry["if_part"]["source"], "borrower != {}");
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
