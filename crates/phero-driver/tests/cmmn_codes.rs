//! The `driver.cmmn` registry band (`E0600`–`E0649`, pherolang#430) is
//! honest: every registered code is reachable from a `.cmmn` source, and
//! the diagnostic carrying it starts with the code followed by the
//! pre-registry message text. A code registered without a reproducer
//! here fails [`every_band_code_has_a_reproducer`] by name.

use std::collections::BTreeSet;

use phero_diagnostics::cmmn::*;
use phero_driver::{
    compile_actors_str, compile_cmmn_str, compile_ddd_str, compile_dmn_str, compile_evt_str,
    CmmnCompilation,
};
use phero_ir::ddd::DddModel;
use phero_ir::dmn::DmnModel;
use phero_ir::events::EventModel;
use phero_ir::ActorModel;

fn fixture(relative: &str) -> (String, String) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/cmmn")
        .join(relative);
    let text = std::fs::read_to_string(&path).expect("read fixture");
    (path.display().to_string(), text)
}

/// The pre-compiled lending + decision buckets every reproducer compiles
/// against.
struct Buckets {
    domains: Vec<(String, String)>,
    designs: Vec<(String, DddModel)>,
    actors: Vec<(String, ActorModel)>,
    events: Vec<(String, EventModel)>,
    decisions: Vec<(String, DmnModel)>,
}

fn buckets() -> Buckets {
    let domains = vec![fixture("lending.mox"), fixture("decision.mox")];
    let inputs = phero_driver::CompileInputs::from_domains(&domains);
    let (evt_path, evt) = fixture("lending.evt");
    let events = compile_evt_str(&evt_path, &evt, &inputs)
        .model
        .expect("events");
    let (actor_path, actor) = fixture("lending.actor");
    let actors = compile_actors_str(&actor_path, &actor, &inputs)
        .model
        .expect("actors");
    let (ddd_path, ddd) = fixture("lending.ddd");
    let design = compile_ddd_str(&ddd_path, &ddd, &inputs)
        .model
        .expect("design");
    let (dmn_path, dmn) = fixture("decision.dmn");
    let decision = compile_dmn_str(&dmn_path, &dmn, &inputs)
        .model
        .expect("decision model");
    Buckets {
        domains,
        designs: vec![(ddd_path, design)],
        actors: vec![(actor_path, actors)],
        events: vec![(evt_path, events)],
        decisions: vec![(dmn_path, decision)],
    }
}

fn compile(source: &str, buckets: &Buckets) -> CmmnCompilation {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/cmmn/case.cmmn");
    compile_cmmn_str(
        path.to_str().expect("utf-8 path"),
        source,
        &phero_driver::CompileInputs::from_domains(&buckets.domains)
            .with_designs(buckets.designs.clone())
            .with_actors(buckets.actors.clone())
            .with_events(buckets.events.clone())
            .with_decisions(buckets.decisions.clone()),
    )
}

/// The imports header every reproducer starts with.
const HEADER: &str = "import \"lending.mox\"\nimport \"decision.mox\"\nimport \"lending.evt\"\n\
import \"lending.actor\"\nimport \"lending.ddd\" as lending\nimport \"decision.dmn\"\n";

/// `(code, case body, the message text after the code)`.
fn reproducers() -> Vec<(&'static str, String, &'static str)> {
    let case = |body: &str| format!("{HEADER}case C {{\n{body}\n}}\n");
    vec![
        (
            E_DUPLICATE_CASE,
            format!("{HEADER}case C {{}}\ncase C {{}}\n"),
            "duplicate case 'C'",
        ),
        (
            E_DUPLICATE_ROLE,
            case("roles {\n role a;\n role a;\n}"),
            "duplicate role 'a' in case 'C'",
        ),
        (
            E_DUPLICATE_CASE_NAME,
            case("task T {}\nmilestone T {}"),
            "duplicate name 'T' in case 'C'",
        ),
        (
            E_UNKNOWN_ROLE_ACTOR,
            case("roles {\n role a as Nobody;\n}"),
            "unknown actor 'Nobody' on role 'a' in case 'C'",
        ),
        (
            E_MISPLACED_CLAUSE,
            case("discretionary milestone M {}"),
            "plan item 'M' in case 'C' cannot be discretionary",
        ),
        (
            E_UNKNOWN_PERFORMER_ROLE,
            case("task T {\n performer: nobody;\n}"),
            "unknown role 'nobody' on task 'T' in case 'C'",
        ),
        (
            E_UNKNOWN_DECISION_BINDING,
            case("decision D {\n invokes LoanAssessmentService;\n inputs { nope }\n}"),
            "unknown input 'nope' on decision task 'D' in case 'C'",
        ),
        (
            E_UNKNOWN_DECISION_SERVICE,
            case("decision D {\n invokes Nope;\n}"),
            "unknown decision service 'Nope' on decision task 'D' in case 'C'",
        ),
        (
            E_MISSING_INVOKES,
            case("decision D {}"),
            "decision task 'D' in case 'C' does not declare an invokes clause",
        ),
        (
            E_UNKNOWN_DESIGN_ALIAS,
            case("service S {\n execute other.X.y;\n}"),
            "unknown design alias 'other' in case 'C'",
        ),
        (
            E_UNKNOWN_EXECUTE_SERVICE,
            case("service S {\n execute lending.Nope.op;\n}"),
            "unknown service 'Nope' in design 'lending' (case 'C')",
        ),
        (
            E_UNKNOWN_EXECUTE_OPERATION,
            case("service S {\n execute lending.CreditAssessmentService.nope;\n}"),
            "unknown operation 'nope' on service 'CreditAssessmentService' in design 'lending' (case 'C')",
        ),
        (
            E_MISSING_EXECUTE,
            case("service S {}"),
            "service 'S' in case 'C' does not declare an execute binding",
        ),
        (
            E_MILESTONE_EXIT_CRITERIA,
            case("task T {}\nmilestone M {\n exit on T.complete;\n}"),
            "milestone 'M' in case 'C' cannot have exit criteria",
        ),
        (
            E_UNKNOWN_TRANSITION,
            case("task T {}\nmilestone M {\n entry on T.exploded;\n}"),
            "unknown transition 'exploded' on plan item 'T' in case 'C'",
        ),
        (
            E_UNKNOWN_ON_PART_SOURCE,
            case("milestone M {\n entry on Nope.complete;\n}"),
            "unknown plan item or case-file item 'Nope' in case 'C'",
        ),
        (
            E_UNKNOWN_CASE_EVENT,
            case("milestone M {\n entry on NoSuchEvent;\n}"),
            "unknown event 'NoSuchEvent' in case 'C'",
        ),
        (
            E_INVALID_CRITERION_CONDITION,
            case("task T {}\nmilestone M {\n entry on T.complete when (1 ==);\n}"),
            "invalid criterion condition: ",
        ),
        (
            E_NON_BOOLEAN_CRITERION_CONDITION,
            case("task T {}\nmilestone M {\n entry on T.complete when (1);\n}"),
            "criterion condition must be boolean, found",
        ),
        (
            E_DECISION_INPUT_UNSUPPLIED,
            case("case_file {\n Assessment[0..1] a;\n}\ndecision D {\n invokes LoanAssessmentService;\n inputs { a }\n}"),
            "decision input 'amount' of service 'LoanAssessmentService' is not supplied by the bound inputs on decision task 'D' in case 'C'",
        ),
        (
            E_UNKNOWN_CASE_CAPABILITY,
            case("requires: AssessCreditt;"),
            "unknown capability 'AssessCreditt' required by the case in case 'C'",
        ),
        (
            E_PERFORMER_NOT_GRANTED,
            case("roles {\n role rm as RelationshipManager;\n}\ntask T {\n performer: rm;\n requires: AssessCredit;\n}"),
            "role 'rm' (actor 'RelationshipManager') performing 'T' in case 'C' is not granted capability 'AssessCredit'",
        ),
        (
            E_MISPLACED_REQUIRES,
            case("milestone M {\n requires: AssessCredit;\n}"),
            "plan item 'M' in case 'C' cannot require a capability",
        ),
        (
            E_MISPLACED_EMITS,
            case("task T {\n emits LoanApplicationSubmitted;\n}"),
            "plan item 'T' in case 'C' cannot emit events",
        ),
        (
            E_CASE_EMITS_UNKNOWN_EVENT,
            case("milestone M {\n emits Nope;\n}"),
            "unknown event 'Nope' emitted by milestone 'M' in case 'C'",
        ),
        (
            E_INVALID_CASE_VERSION,
            case("version \"1.2\";"),
            "invalid version '1.2' on case 'C'",
        ),
        (
            E_DECISION_OUTPUT_UNMATCHED,
            case("case_file {\n Application[1..1] app;\n}\ndecision D {\n invokes LoanAssessmentService;\n inputs { app }\n outputs { app }\n}"),
            "decision output 'app' (Application) on decision task 'D' in case 'C' matches no output of service 'LoanAssessmentService'",
        ),
        (
            E_INVALID_CASE_START,
            case("case_file {\n Borrower[0..1] b;\n}\nstart on b.create;"),
            "invalid start trigger 'b.create' on case 'C'",
        ),
        (
            E_INVALID_TIMER,
            case("timer T {\n after \"72 hours\";\n}"),
            "invalid timer 'T' in case 'C': '72 hours' is not an ISO-8601 duration",
        ),
        (
            E_TIMER_FORBIDDEN_MEMBER,
            case("task A {}\ntimer T {\n after \"PT1H\";\n entry on A.complete;\n}"),
            "timer 'T' in case 'C' cannot carry entry criteria",
        ),
        (
            E_UNBOUND_SERVICE_PARAMETER,
            case("case_file {\n Borrower[0..1] borrower;\n}\nservice S {\n execute lending.CreditAssessmentService.assess;\n inputs { borrower }\n}"),
            "parameter 'statements' of 'CreditAssessmentService.assess' is not bound on service task 'S' in case 'C'",
        ),
    ]
}

/// Asserts one diagnostic of `compilation` is `"<code> <text>…"`.
fn assert_coded(compilation: &CmmnCompilation, code: &str, text: &str) {
    let expected = format!("{code} {text}");
    assert!(
        compilation
            .diagnostics
            .iter()
            .any(|(_, diagnostic)| diagnostic.message.starts_with(&expected)),
        "expected a diagnostic starting {expected:?}, found {:?}",
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| &diagnostic.message)
            .collect::<Vec<_>>()
    );
    assert!(compilation.model.is_none(), "{code} drops the artifact");
}

#[test]
fn every_reproducer_carries_its_code() {
    let buckets = buckets();
    for (code, source, text) in reproducers() {
        assert_coded(&compile(&source, &buckets), code, text);
    }
}

/// The ambiguity codes need a second provider in a bucket.
#[test]
fn ambiguity_reproducers_carry_their_codes() {
    let mut buckets = buckets();
    let mut twin = buckets.events[0].clone();
    twin.0 = twin.0.replace("lending.evt", "twin.evt");
    buckets.events.push(twin);
    let source = format!(
        "{HEADER}import \"twin.evt\"\ncase C {{\nmilestone M {{\n entry on LoanApplicationSubmitted;\n}}\n}}\n"
    );
    assert_coded(
        &compile(&source, &buckets),
        E_AMBIGUOUS_CASE_EVENT,
        "ambiguous event 'LoanApplicationSubmitted' in case 'C'",
    );

    let mut buckets = self::buckets();
    let design = &mut buckets.designs[0].1;
    let mut module = design.modules[0].clone();
    module.name.push_str("_twin");
    design.modules.push(module);
    let source = format!(
        "{HEADER}case C {{\nservice S {{\n execute lending.CreditAssessmentService.assess;\n}}\n}}\n"
    );
    assert_coded(
        &compile(&source, &buckets),
        E_AMBIGUOUS_EXECUTE_SERVICE,
        "ambiguous service 'CreditAssessmentService' in design 'lending' (case 'C')",
    );
}

#[test]
fn every_band_code_has_a_reproducer() {
    let mut covered: BTreeSet<&str> = reproducers().iter().map(|(code, ..)| *code).collect();
    covered.insert(E_AMBIGUOUS_CASE_EVENT);
    covered.insert(E_AMBIGUOUS_EXECUTE_SERVICE);
    covered.insert(E_SERVICE_CAPABILITY_UNREACHABLE);
    // A warning: reproduced by `executing_an_abstract_operation_warns`.
    covered.insert(E_EXECUTE_ABSTRACT_OPERATION);
    // A warning over a designed aggregate: reproduced by
    // `cmmn_lifecycle::a_non_root_member_item_warns_and_stays_by_value`.
    covered.insert(E_CASE_FILE_NON_ROOT);
    let registered: BTreeSet<&str> = phero_diagnostics::all()
        .iter()
        .filter(|entry| entry.band == CMMN_BAND)
        .map(|entry| entry.code)
        .collect();
    let missing: Vec<_> = registered.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "codes without a reproducer: {missing:?}"
    );
}

/// The CM3 service lint (a warning, so the artifact survives): no case role
/// reaches the executed operation's capability.
#[test]
fn an_unreachable_service_capability_is_a_coded_warning() {
    let buckets = buckets();
    let source = format!(
        "{HEADER}case C {{\nroles {{\n role rm as RelationshipManager;\n}}\nservice S {{\n execute lending.CreditAssessmentService.assess;\n}}\n}}\n"
    );
    let compilation = compile(&source, &buckets);
    let expected = format!(
        "{E_SERVICE_CAPABILITY_UNREACHABLE} service 'S' in case 'C' executes \
         'CreditAssessmentService.assess', which requires capability 'AssessCredit' that no case \
         role's actor holds"
    );
    assert!(
        compilation
            .diagnostics
            .iter()
            .any(|(_, diagnostic)| !diagnostic.is_error() && diagnostic.message == expected),
        "{:?}",
        compilation.diagnostics
    );
    assert!(compilation.model.is_some(), "a lint keeps the artifact");

    // A role bound to the granted actor silences it, and a granted performer
    // passes the E0625 check.
    let source = format!(
        "{HEADER}case C {{\nroles {{\n role analyst as CreditAnalyst;\n}}\nservice S {{\n execute lending.CreditAssessmentService.assess;\n}}\ntask T {{\n performer: analyst;\n requires: AssessCredit;\n}}\n}}\n"
    );
    let compilation = compile(&source, &buckets);
    // `assess` is abstract: the E0635 warning (pherolang#465) is the one
    // diagnostic left.
    assert!(
        compilation
            .diagnostics
            .iter()
            .all(|(_, diagnostic)| diagnostic.message.starts_with(E_EXECUTE_ABSTRACT_OPERATION)),
        "{:?}",
        compilation.diagnostics
    );
    let case = &compilation.model.expect("artifact").cases[0];
    let task = case
        .plan_items
        .iter()
        .find(|item| item.name == "T")
        .expect("T");
    assert_eq!(task.requires.as_deref(), Some("AssessCredit"));
    assert_eq!(
        task.requires_ref
            .as_ref()
            .and_then(|reference| reference.declared_in.as_deref()),
        Some("Lending")
    );
}

/// pherolang#464 — a timer: the duration grammar, the repeat count, the
/// forbidden flags, and the misplaced clause; a valid timer lowers.
#[test]
fn timers_validate_and_lower() {
    let buckets = buckets();
    let case = |body: &str| format!("{HEADER}case C {{\n{body}\n}}\n");
    for (body, expected) in [
        (
            "timer T {}",
            "E0632 invalid timer 'T' in case 'C': no `after` duration",
        ),
        (
            "timer T {\n after \"P\";\n}",
            "E0632 invalid timer 'T' in case 'C': 'P' is not an ISO-8601 duration",
        ),
        (
            "timer T {\n after \"PT\";\n}",
            "E0632 invalid timer 'T' in case 'C': 'PT' is not an ISO-8601 duration",
        ),
        (
            "timer T {\n after \"PT1M2H\";\n}",
            "E0632 invalid timer 'T' in case 'C': 'PT1M2H' is not an ISO-8601 duration",
        ),
        (
            "timer T {\n after \"PT1H\";\n repeat 0;\n}",
            "E0632 invalid timer 'T' in case 'C': repeat count 0 is not a positive count",
        ),
        (
            "timer T {\n after \"PT1H\";\n required;\n}",
            "E0633 timer 'T' in case 'C' cannot carry `required`",
        ),
        (
            "task A {\n after \"PT1H\";\n}",
            "E0604 plan item 'A' in case 'C' cannot declare a timer duration",
        ),
    ] {
        let compilation = compile(&case(body), &buckets);
        assert!(
            compilation
                .diagnostics
                .iter()
                .any(|(_, diagnostic)| diagnostic.message == expected),
            "{body}: expected {expected:?}, found {:?}",
            compilation.diagnostics
        );
    }
    for duration in ["PT72H", "P1DT12H", "P2W", "PT1M30.5S", "P1Y"] {
        let compilation = compile(
            &case(&format!(
                "timer T {{\n after \"{duration}\";\n repeat 2;\n}}\ntask A {{\n entry on T.occur;\n}}"
            )),
            &buckets,
        );
        let model = compilation
            .model
            .unwrap_or_else(|| panic!("{duration}: {:?}", compilation.diagnostics));
        assert_eq!(
            model.cases[0].plan_items[0].kind,
            phero_ir::cmmn::PlanItemKind::Timer(phero_ir::cmmn::TimerDef {
                duration: duration.to_string(),
                repeat: Some(2),
            })
        );
    }
}

/// pherolang#467 — a service task's `inputs` binds every operation
/// parameter: explicit entries, then listed items by name. The resolved
/// bindings lower as `parameters`; without an `inputs` clause the by-name
/// binding is best-effort (complete or nothing, never an error).
#[test]
fn service_parameters_bind_and_lower() {
    use phero_ir::cmmn::{ParameterSource, PlanItemKind};
    let buckets = buckets();
    let case = |body: &str| format!("{HEADER}case C {{\n{body}\n}}\n");
    let file = "case_file {\n FinancialStatements[] financials;\n Borrower[0..1] borrower;\n}\n";
    let parameters = |source: &str| {
        let compilation = compile(&case(source), &buckets);
        let model = compilation
            .model
            .unwrap_or_else(|| panic!("{source}: {:?}", compilation.diagnostics));
        let PlanItemKind::Service(service) = &model.cases[0]
            .plan_items
            .iter()
            .find(|item| item.name == "S")
            .expect("service")
            .kind
        else {
            panic!("a service task")
        };
        service.parameters.clone()
    };
    let source = |parameter: &str, item: &str| ParameterSource {
        parameter: parameter.to_string(),
        item: item.to_string(),
        path: None,
    };
    assert_eq!(
        parameters(&format!(
            "{file}service S {{\n execute lending.CreditAssessmentService.assess;\n inputs {{ statements = financials borrower }}\n}}"
        )),
        [source("statements", "financials"), source("borrower", "borrower")]
    );
    // No `inputs` clause: `borrower` binds by name, `statements` cannot, so
    // nothing lowers and nothing is reported.
    assert!(parameters(&format!(
        "{file}service S {{\n execute lending.CreditAssessmentService.assess;\n}}"
    ))
    .is_empty());

    for (body, expected) in [
        (
            "service S {\n execute lending.CreditAssessmentService.assess;\n inputs { nope = borrower borrower }\n}",
            "E0634 input binding 'nope = borrower' on service task 'S' in case 'C' does not resolve",
        ),
        (
            "service S {\n execute lending.CreditAssessmentService.assess;\n inputs { statements = borrower borrower }\n}",
            "E0634 input binding 'statements = borrower' on service task 'S' in case 'C' does not resolve",
        ),
        (
            "service S {\n execute lending.CreditAssessmentService.assess;\n inputs { statements = financials.nope borrower }\n}",
            "E0634 input binding 'statements = financials.nope' on service task 'S' in case 'C' does not resolve",
        ),
        (
            "service S {\n execute lending.CreditAssessmentService.assess;\n inputs { statements = financials ghost }\n}",
            "E0634 input binding 'ghost' on service task 'S' in case 'C' does not resolve",
        ),
        (
            "decision D {\n invokes LoanAssessmentService;\n inputs { amount = borrower }\n}",
            "E0634 input binding 'amount = borrower' on decision task 'D' in case 'C' does not resolve",
        ),
    ] {
        let compilation = compile(&case(&format!("{file}{body}")), &buckets);
        assert!(
            compilation
                .diagnostics
                .iter()
                .any(|(_, diagnostic)| diagnostic.message == expected),
            "{body}: expected {expected:?}, found {:?}",
            compilation.diagnostics
        );
        assert!(compilation.model.is_none());
    }
}

/// pherolang#465 — `execute` naming an operation with no body, delegation,
/// or body receiver is the E0635 warning; the artifact survives.
#[test]
fn executing_an_abstract_operation_warns() {
    let buckets = buckets();
    let source = format!(
        "{HEADER}case C {{\nservice S {{\n execute lending.CreditAssessmentService.assess;\n}}\n}}\n"
    );
    let compilation = compile(&source, &buckets);
    let expected = format!(
        "{E_EXECUTE_ABSTRACT_OPERATION} service task 'S' in case 'C' executes \
         'CreditAssessmentService.assess', which has no body or delegation"
    );
    assert!(
        compilation
            .diagnostics
            .iter()
            .any(|(_, diagnostic)| !diagnostic.is_error() && diagnostic.message == expected),
        "{:?}",
        compilation.diagnostics
    );
    assert!(compilation.model.is_some(), "a warning keeps the artifact");
}
