//! The per-call `invokes` clauses (pherolang#512): the mapping block, the
//! `refuse when` clause, and the `effective` per-record model selection.
//! The conformance fixture (`tests/conformance/ddd/invocations/`) pins the
//! artifact shape of every clause against its golden; the error tests pin
//! each compile error (E0256–E0261) and the plain-compile behavior.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use phero_driver::{compile_ddd_str, compile_dmn_str, CompileInputs, DddCompilation, Severity};
use phero_ir::ddd::{DddModel, MappingDirection};
use phero_ir::dmn::DmnModel;

fn workspace_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../")
            .canonicalize()
            .expect("workspace root")
    })
}

const DIR: &str = "tests/conformance/ddd/invocations";
const DESIGN: &str = "payroll.ddd";
const DOMAIN: &str = "payroll.mox";
const ARTIFACT: &str = "payroll.ddd.json";
/// The `.dmn` imports, keyed as the design writes them.
const DECISION_MODELS: [&str; 4] = [
    "paye.dmn",
    "kiwisaver.dmn",
    "holidays-act@2025-04-01.dmn",
    "holidays-act@2026-04-01.dmn",
];

fn read(name: &str) -> String {
    let path = workspace_root().join(DIR).join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {name}: {error}"))
}

/// One fixture decision model compiled the way the CLI does, keyed by the
/// import string the design writes.
fn decision_model(name: &str) -> (String, DmnModel) {
    let compilation = compile_dmn_str(
        name,
        &read(name),
        &CompileInputs::new().with_tables([]).with_events([]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "{name} must compile clean: {:?}",
        compilation.diagnostics
    );
    (name.to_string(), compilation.model.expect("dmn artifact"))
}

fn decisions() -> Vec<(String, DmnModel)> {
    DECISION_MODELS
        .iter()
        .map(|name| decision_model(name))
        .collect()
}

fn compile(source: &str, decisions: Vec<(String, DmnModel)>) -> DddCompilation {
    compile_ddd_str(
        DESIGN,
        source,
        &CompileInputs::from_domains(&[(DOMAIN.to_string(), read(DOMAIN))])
            .with_actors([])
            .with_decisions(decisions),
    )
}

fn clean(compilation: DddCompilation) -> DddModel {
    assert!(
        compilation.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        compilation.diagnostics
    );
    compilation.model.expect("design artifact")
}

/// The one diagnostic of a failed compile, asserted an error carrying
/// `code`.
fn single_error(compilation: &DddCompilation, code: &str) -> String {
    let errors: Vec<_> = compilation
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.severity == Severity::Error)
        .collect();
    assert_eq!(errors.len(), 1, "expected one error: {errors:?}");
    let message = errors[0].1.message.clone();
    assert!(message.starts_with(code), "expected {code}: {message}");
    message
}

#[test]
fn conformance_invocations_match_golden_artifact() {
    let model = clean(compile(&read(DESIGN), decisions()));
    let json = model.to_json_pretty().expect("serialize IR");
    let artifact = workspace_root().join(DIR).join(ARTIFACT);
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        phero_testkit::write_golden_atomic(&artifact, &json);
        eprintln!("updated {}", artifact.display());
        return;
    }
    let expected = std::fs::read_to_string(&artifact).unwrap_or_else(|_| {
        panic!(
            "missing golden artifact {}; regenerate with PHERO_UPDATE_FIXTURES=1",
            artifact.display()
        )
    });
    assert_eq!(
        json, expected,
        "the invocations artifact drifted from its golden"
    );
}

/// The acceptance's `.ddd.json` round trip: the golden deserializes into the
/// same model and re-serializes byte-identically.
#[test]
fn the_golden_round_trips_its_new_fields() {
    let artifact = std::fs::read_to_string(workspace_root().join(DIR).join(ARTIFACT))
        .expect("read the golden");
    let model = DddModel::from_json(&artifact).expect("the golden deserializes");
    let operations = &model.modules[0].services[0].operations;

    let assess = &operations[0].decision_refs;
    assert_eq!(assess[0].mappings[0].direction, MappingDirection::Output);
    assert_eq!(assess[0].mappings[0].feature, "paye_status");
    assert_eq!(assess[1].mappings[1].direction, MappingDirection::Input);
    assert_eq!(assess[1].mappings[1].name, "worked");

    let approve = &operations[1].decision_refs[0];
    assert_eq!(
        approve.refuse_when.as_deref(),
        Some(r#"compliance_status == "Non-Compliant""#)
    );
    let selection = approve.effective.as_ref().expect("the effective selection");
    assert_eq!(selection.field, "asOf");
    let dates: Vec<&str> = selection
        .candidates
        .iter()
        .map(|candidate| candidate.effective.as_str())
        .collect();
    assert_eq!(dates, ["2025-04-01", "2026-04-01"]);
    // The companion names the latest-effective version.
    assert_eq!(
        approve.contract.as_deref(),
        Some("holidays-act@2026-04-01.dmn")
    );
    assert_eq!(approve.version.as_deref(), Some("2.0.0"));

    assert_eq!(model.to_json_pretty().expect("serialize"), artifact);
}

/// Without decision models the clauses lower as authored: the mappings and
/// the refusal ride along, the selection carries its field but no
/// candidates, and nothing is validated against a service.
#[test]
fn a_plain_compile_lowers_the_clauses_unresolved() {
    let model = clean(compile(&read(DESIGN), Vec::new()));
    let approve = &model.modules[0].services[0].operations[1].decision_refs[0];
    assert!(approve.contract.is_none());
    assert!(approve.refuse_when.is_some());
    let selection = approve.effective.as_ref().expect("the selection");
    assert_eq!(selection.field, "asOf");
    assert!(selection.candidates.is_empty());
}

#[test]
fn an_unknown_output_name_is_e0256() {
    let source = read(DESIGN).replace("compliance_status as paye_status", "status as paye_status");
    let message = single_error(&compile(&source, decisions()), "E0256");
    assert!(message.contains("declares no output 'status'"), "{message}");
}

#[test]
fn an_unknown_input_name_is_e0256() {
    let source = read(DESIGN).replace("worked <-", "hours <-");
    let message = single_error(&compile(&source, decisions()), "E0256");
    assert!(message.contains("declares no input 'hours'"), "{message}");
}

#[test]
fn a_name_mapped_twice_is_e0256_even_unresolved() {
    let source = read(DESIGN).replace(
        "compliance_status as paye_status }",
        "compliance_status as paye_status, compliance_status as kiwisaver_status }",
    );
    let message = single_error(&compile(&source, Vec::new()), "E0256");
    assert!(message.contains("mapped twice"), "{message}");
}

#[test]
fn a_target_outside_the_class_is_e0257_without_decision_models() {
    let source = read(DESIGN).replace("as paye_status", "as paye");
    let message = single_error(&compile(&source, Vec::new()), "E0257");
    assert!(
        message.contains("'paye'") && message.contains("class 'TaxCalculation'"),
        "{message}"
    );
}

#[test]
fn a_non_boolean_or_ill_typed_refusal_is_e0258() {
    let source = read(DESIGN).replace(
        r#"(compliance_status == "Non-Compliant")"#,
        "(compliance_status == 3)",
    );
    single_error(&compile(&source, decisions()), "E0258");

    let source = read(DESIGN).replace(r#"(compliance_status == "Non-Compliant")"#, "(days)");
    let message = single_error(&compile(&source, decisions()), "E0258");
    assert!(message.contains("must be boolean"), "{message}");
}

/// The refusal reads the record's features beside the decided outputs.
#[test]
fn a_refusal_reads_record_features_too() {
    let source = read(DESIGN).replace(
        r#"(compliance_status == "Non-Compliant")"#,
        r#"(compliance_status == "Non-Compliant" && days > 0)"#,
    );
    clean(compile(&source, decisions()));
}

#[test]
fn an_unparsable_refusal_is_e0258_without_decision_models() {
    let source = read(DESIGN).replace(
        r#"(compliance_status == "Non-Compliant")"#,
        "(compliance_status ==)",
    );
    single_error(&compile(&source, Vec::new()), "E0258");
}

#[test]
fn a_selector_that_is_not_a_date_feature_is_e0259() {
    let source = read(DESIGN).replace("effective asOf", "effective days");
    let message = single_error(&compile(&source, Vec::new()), "E0259");
    assert!(
        message.contains("not a date feature of class 'LeaveRequest'"),
        "{message}"
    );
}

#[test]
fn a_version_without_an_iso_effective_date_is_e0260() {
    let mut decisions = decisions();
    decisions[2]
        .1
        .metadata
        .retain(|metadata| metadata.kind != phero_ir::dmn::MetadataKind::Effective);
    let message = single_error(&compile(&read(DESIGN), decisions), "E0260");
    assert!(
        message.contains("'holidays-act@2025-04-01.dmn'"),
        "{message}"
    );
}

#[test]
fn two_versions_on_one_effective_date_are_e0261() {
    let mut decisions = decisions();
    for metadata in &mut decisions[3].1.metadata {
        if metadata.kind == phero_ir::dmn::MetadataKind::Effective {
            metadata.value = "2025-04-01".to_string();
        }
    }
    let message = single_error(&compile(&read(DESIGN), decisions), "E0261");
    assert!(message.contains("effective \"2025-04-01\""), "{message}");
}
