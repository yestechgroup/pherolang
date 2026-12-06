//! Golden-artifact conformance test: compiling the canonical `.dmn`
//! decision models against their imported domain models and external
//! markdown decision tables must produce an [`phero_ir::dmn::DmnModel`]
//! whose pretty JSON byte-matches the committed golden artifacts, and the
//! artifacts must round-trip through `from_json`. Negative cases pin the
//! driver's validation diagnostics (the `dmn.check` band).
//!
//! Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test
//! dmn_golden`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use phero_driver::{compile_dmn_str, Diagnostic, DmnCompilation};

fn workspace_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../")
            .canonicalize()
            .expect("workspace root")
    })
}

fn fixture_path(relative: &str) -> PathBuf {
    workspace_root().join(relative)
}

const MODEL_PATH: &str = "tests/conformance/dmn/kiwisaver.dmn";
const DOMAIN_PATH: &str = "kiwisaver.mox";
const EVENT_PATH: &str = "kiwisaver.evt";
const MODEL_ARTIFACT_PATH: &str = "tests/conformance/dmn/kiwisaver.dmn.json";
const MINIMAL_PATH: &str = "tests/conformance/dmn/minimal.dmn";
const MINIMAL_ARTIFACT_PATH: &str = "tests/conformance/dmn/minimal.dmn.json";
const LENDING_1_PATH: &str = "tests/conformance/dmn/lending-1.dmn";
const LENDING_2_PATH: &str = "tests/conformance/dmn/lending-2.dmn";
const LENDING_1_ARTIFACT_PATH: &str = "tests/conformance/dmn/lending-1.dmn.json";
const LENDING_2_ARTIFACT_PATH: &str = "tests/conformance/dmn/lending-2.dmn.json";
const TABLE_PATHS: [&str; 2] = [
    "tests/conformance/dmn/tables/eligibility.md",
    "tests/conformance/dmn/tables/contributions.md",
];

/// Compiles the fixture's `.evt` contract the way the CLI does: the
/// contract's own `kiwisaver.mox` import resolves relative to it, and the
/// compiled `EventModel` joins the events bucket under the import string
/// the model writes.
fn compile_event(
    model_dir: &Path,
    domain_absolute: &Path,
    domain: &str,
) -> (String, phero_ir::events::EventModel) {
    let event_absolute = model_dir.join(EVENT_PATH);
    let source = std::fs::read_to_string(&event_absolute)
        .unwrap_or_else(|error| panic!("read conformance contract {EVENT_PATH}: {error}"));
    let compilation = phero_driver::compile_evt_str(
        event_absolute.to_str().expect("utf-8 contract path"),
        &source,
        &phero_driver::CompileInputs::from_domains(&[(
            domain_absolute
                .to_str()
                .expect("utf-8 domain path")
                .to_string(),
            domain.to_string(),
        )]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "conformance contract must compile clean: {:?}",
        compilation.diagnostics
    );
    let model = compilation
        .model
        .unwrap_or_else(|| panic!("{EVENT_PATH} must lower to an event artifact"));
    (EVENT_PATH.to_string(), model)
}

/// Compiles the kiwisaver fixture the way the CLI does: the domain, the
/// event contract, and the tables resolve relative to the model file, the
/// domain text is provided under its resolved absolute path, the contract
/// under the import string the model writes, and the tables under the
/// paths the `logic table` clauses write.
fn compile_conformance() -> DmnCompilation {
    let model_absolute = fixture_path(MODEL_PATH);
    let source = std::fs::read_to_string(&model_absolute)
        .unwrap_or_else(|error| panic!("read conformance model {MODEL_PATH}: {error}"));
    let model_dir = model_absolute.parent().expect("model directory");

    let domain_absolute = model_dir.join(DOMAIN_PATH);
    let domain = std::fs::read_to_string(&domain_absolute)
        .unwrap_or_else(|error| panic!("read conformance domain {DOMAIN_PATH}: {error}"));

    let events = [compile_event(model_dir, &domain_absolute, &domain)];

    let mut tables: Vec<(String, String)> = Vec::new();
    for relative in TABLE_PATHS {
        let absolute = fixture_path(relative);
        let content = std::fs::read_to_string(&absolute)
            .unwrap_or_else(|error| panic!("read conformance table {relative}: {error}"));
        let written = format!(
            "./{}",
            absolute
                .strip_prefix(model_dir)
                .expect("table inside the model directory")
                .to_string_lossy()
        );
        tables.push((written, content));
    }

    compile_dmn_str(
        model_absolute.to_str().expect("utf-8 path"),
        &source,
        &phero_driver::CompileInputs::from_domains(&[(
            domain_absolute.to_str().expect("utf-8 path").to_string(),
            domain,
        )])
        .with_tables(tables.to_vec())
        .with_events(events.to_vec()),
    )
}

#[test]
fn conformance_decision_model_matches_golden_artifact() {
    let compilation = compile_conformance();
    assert!(
        compilation.diagnostics.is_empty(),
        "conformance model must compile clean: {:?}",
        compilation.diagnostics
    );
    let model = compilation
        .model
        .as_ref()
        .expect("clean compile yields the artifact");
    assert_eq!(
        model.format_version,
        phero_ir::dmn::DMN_MODEL_FORMAT_VERSION
    );
    assert_eq!(model.name.as_deref(), Some("KiwiSaver"));
    assert_eq!(model.inputs.len(), 9);
    assert_eq!(model.decisions.len(), 3);
    assert_eq!(model.business_knowledge_models.len(), 1);
    assert_eq!(model.knowledge_sources.len(), 2);
    assert_eq!(model.services.len(), 1);
    assert_eq!(model.views.len(), 1);
    // The DMN → EVT edge (rule 14): the fixture's emitting decision
    // carries its outcome events, gated and bare.
    let contributing = model
        .decisions
        .iter()
        .find(|decision| decision.name == "calculate_contributions")
        .expect("the emitting decision");
    assert_eq!(contributing.emits.len(), 2);
    assert_eq!(contributing.emits[0].event, "ContributionRecorded");
    assert_eq!(
        contributing.emits[0].when.as_deref(),
        Some("compliance_status = \"compliant\"")
    );
    assert_eq!(contributing.emits[1].event, "VoluntaryContribution");
    assert_eq!(contributing.emits[1].when, None);
    assert!(
        model
            .decisions
            .iter()
            .all(|decision| decision.name == "calculate_contributions"
                || decision.emits.is_empty()),
        "only the emitting decision carries emits"
    );

    let json = model.to_json_pretty().expect("serialize IR");
    let artifact = fixture_path(MODEL_ARTIFACT_PATH);
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::create_dir_all(artifact.parent().unwrap()).unwrap();
        std::fs::write(&artifact, &json).unwrap();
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
        "decision model artifact for {MODEL_PATH} drifted from the golden file"
    );
}

#[test]
fn minimal_decision_model_matches_golden_artifact() {
    let model_absolute = fixture_path(MINIMAL_PATH);
    let source = std::fs::read_to_string(&model_absolute)
        .unwrap_or_else(|error| panic!("read conformance model {MINIMAL_PATH}: {error}"));
    let compilation = compile_dmn_str(
        model_absolute.to_str().expect("utf-8 path"),
        &source,
        &phero_driver::CompileInputs::new()
            .with_tables([])
            .with_events([]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "the minimal architecture-first model must compile clean: {:?}",
        compilation.diagnostics
    );
    let model = compilation
        .model
        .as_ref()
        .expect("clean compile yields the artifact");
    // Architecture-first: the logic-less decision lowers with its contract.
    assert_eq!(model.decisions.len(), 1);
    assert!(model.decisions[0].logic.is_none());

    let json = model.to_json_pretty().expect("serialize IR");
    let artifact = fixture_path(MINIMAL_ARTIFACT_PATH);
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::write(&artifact, &json).unwrap();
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
        "decision model artifact for {MINIMAL_PATH} drifted from the golden file"
    );
}

#[test]
fn golden_artifacts_round_trip_through_from_json() {
    let compilation = compile_conformance();
    let model = compilation.model.as_ref().expect("clean compile");
    let json = model.to_json_pretty().expect("serialize IR");
    let round = phero_ir::dmn::DmnModel::from_json(&json).expect("round-trip");
    assert_eq!(&round, model);
}

/// The versioned lending pair (pherolang#154): the same `LoanAssessment`
/// service contract at 1.5.0 and 2.0.0. Each model compiles alone (the
/// `.dmn` side stays permissive — `version` metadata is a free string
/// until a pin joins against it), lowers its metadata into the artifact,
/// and byte-matches its golden.
#[test]
fn the_versioned_lending_pair_matches_golden_artifacts() {
    for (model_path, artifact_path, version) in [
        (LENDING_1_PATH, LENDING_1_ARTIFACT_PATH, "1.5.0"),
        (LENDING_2_PATH, LENDING_2_ARTIFACT_PATH, "2.0.0"),
    ] {
        let model_absolute = fixture_path(model_path);
        let source = std::fs::read_to_string(&model_absolute).expect("read the lending fixture");
        let compilation = compile_dmn_str(
            model_absolute.to_str().expect("utf-8 path"),
            &source,
            &phero_driver::CompileInputs::new()
                .with_tables([])
                .with_events([]),
        );
        assert!(
            compilation.diagnostics.is_empty(),
            "the lending fixture must compile clean: {:?}",
            compilation.diagnostics
        );
        let model = compilation
            .model
            .as_ref()
            .expect("clean compile yields the artifact");
        // The declared `version` metadata rides the artifact.
        assert_eq!(
            model
                .metadata
                .iter()
                .find(|metadata| metadata.kind == phero_ir::dmn::MetadataKind::Version)
                .map(|metadata| metadata.value.as_str()),
            Some(version),
            "{model_path} carries its version metadata"
        );
        assert_eq!(model.services.len(), 1);
        assert_eq!(model.services[0].name, "LoanAssessment");

        let json = model.to_json_pretty().expect("serialize IR");
        let artifact = fixture_path(artifact_path);
        if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
            std::fs::write(&artifact, &json).unwrap();
            eprintln!("updated {}", artifact.display());
            continue;
        }
        let expected = std::fs::read_to_string(&artifact).unwrap_or_else(|_| {
            panic!(
                "missing golden artifact {}; regenerate with PHERO_UPDATE_FIXTURES=1",
                artifact.display()
            )
        });
        assert_eq!(
            json, expected,
            "decision model artifact for {model_path} drifted from the golden file"
        );
    }
}

#[test]
fn conformance_models_are_fmt_stable() {
    for relative in [MODEL_PATH, MINIMAL_PATH, LENDING_1_PATH, LENDING_2_PATH] {
        let source =
            std::fs::read_to_string(fixture_path(relative)).expect("read conformance model");
        let once = phero_syntax::format_dmn(&source)
            .unwrap_or_else(|error| panic!("format {relative}: {error:?}"));
        assert_eq!(source, once, "{relative} is not formatter-canonical");
        let twice = phero_syntax::format_dmn(&once).expect("format twice");
        assert_eq!(once, twice, "{relative} formatting is not a fixpoint");
    }
}

// --- negative cases ----------------------------------------------------------

fn compile(source: &str, domains: &[(&str, &str)], tables: &[(&str, &str)]) -> DmnCompilation {
    compile_with_events(source, domains, tables, &[])
}

/// [`compile`] with rule 14's events bucket: each `(authored import
/// string, compiled contract)` pair the `emits` resolution joins against.
fn compile_with_events(
    source: &str,
    domains: &[(&str, &str)],
    tables: &[(&str, &str)],
    events: &[(String, phero_ir::events::EventModel)],
) -> DmnCompilation {
    let domains = domains
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect::<Vec<_>>();
    let tables = tables
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect::<Vec<_>>();
    compile_dmn_str(
        "model.dmn",
        source,
        &phero_driver::CompileInputs::from_domains(&domains)
            .with_tables(tables.to_vec())
            .with_events(events.to_vec()),
    )
}

/// Asserts exactly one diagnostic whose message contains `needle`, and that
/// the artifact was withheld.
fn expect_diagnostic<'a>(compilation: &'a DmnCompilation, needle: &str) -> &'a Diagnostic {
    let matches: Vec<&Diagnostic> = compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic)
        .filter(|diagnostic| diagnostic.message.contains(needle))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one diagnostic containing {needle:?}, got {:?}",
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| &diagnostic.message)
            .collect::<Vec<_>>()
    );
    assert!(
        compilation.model.is_none(),
        "errors must withhold the artifact"
    );
    matches[0]
}

const DOMAIN: &str = r#"
package nz.example

enum Grade {
    A as "a" = 0
    B as "b" = 1
}

class Applicant {
    Grade grade
}
"#;

#[test]
fn unknown_output_type_names_the_decision() {
    let source = r#"
decision_model M {
    inputs { flag: boolean; }

    decisions {
        decision d {
            output Foo;
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0200 unknown type 'Foo' on decision output 'd'",
    );
}

#[test]
fn unknown_input_type_names_the_input() {
    let source = r#"
decision_model M {
    inputs { age: Years; }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(&compilation, "E0200 unknown type 'Years' on input 'age'");
}

#[test]
fn domain_types_resolve_against_the_imported_union() {
    let source = r#"
import "library.mox";

decision_model M {
    inputs { grade: Grade; }

    decisions {
        decision d {
            output Grade;
        }
    }
}
"#;
    let compilation = compile(source, &[("library.mox", DOMAIN)], &[]);
    assert!(
        compilation.diagnostics.is_empty(),
        "domain types resolve: {:?}",
        compilation.diagnostics
    );
}

#[test]
fn duplicate_element_names_error() {
    let source = r#"
decision_model M {
    inputs { flag: boolean; }

    decisions {
        decision draft { output boolean; }
        decision draft { output int; }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(&compilation, "E0204 duplicate decision 'draft'");
}

#[test]
fn duplicate_metadata_errors() {
    let source = r#"
decision_model M {
    id "one";
    id "two";
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(&compilation, "E0214 duplicate 'id' metadata");
}

#[test]
fn unknown_information_requirement_errors() {
    let source = r#"
decision_model M {
    inputs { flag: boolean; }

    decisions {
        decision d {
            output boolean;
        }
    }

    requirements {
        information { d requires nope; }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0201 unknown input or decision 'nope' required by decision 'd'",
    );
}

#[test]
fn a_requirement_on_a_non_decision_errors() {
    let source = r#"
decision_model M {
    inputs { flag: boolean; }
    requirements {
        information { flag requires flag; }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0201 'flag' is not a decision; requirements are carried by decisions",
    );
}

#[test]
fn unknown_knowledge_requirement_errors() {
    let source = r#"
decision_model M {
    decisions {
        decision d { output boolean; }
    }

    requirements {
        knowledge { d invokes nope; }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0202 unknown knowledge model 'nope' invoked by decision 'd'",
    );
}

#[test]
fn unknown_authority_requirement_errors() {
    let source = r#"
decision_model M {
    decisions {
        decision d { output boolean; }
    }

    requirements {
        authority { d governed_by nope; }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0203 unknown knowledge source 'nope' governed by decision 'd'",
    );
}

#[test]
fn a_decision_cycle_is_reported_with_its_path() {
    let source = r#"
decision_model M {
    decisions {
        decision a { output boolean; }
        decision b { output boolean; }
    }

    requirements {
        information { a requires b; b requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(&compilation, "E0205 decision cycle: 'a' -> 'b' -> 'a'");
}

#[test]
fn unknown_service_endpoints_error() {
    let source = r#"
decision_model M {
    inputs { flag: boolean; }

    decisions {
        decision d { output boolean; }
    }

    services {
        service Assess {
        inputs { nope }
        outputs { d nope2 }
            encapsulates { nope3 }
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0206 unknown input 'nope' on decision service 'Assess'",
    );
    expect_diagnostic(
        &compilation,
        "E0206 unknown decision 'nope2' on decision service 'Assess'",
    );
    expect_diagnostic(
        &compilation,
        "E0206 unknown decision 'nope3' on decision service 'Assess'",
    );
}

#[test]
fn unknown_view_elements_error() {
    let source = r#"
decision_model M {
    decisions {
        decision d { output boolean; }
    }

    views {
        view v {
            show { d nope }
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(&compilation, "E0207 unknown element 'nope' in view 'v'");
}

#[test]
fn an_unknown_invoked_model_errors() {
    let source = r#"
decision_model M {
    decisions {
        decision d {
            output int;
            logic invoke nope { x: "1" }
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0202 unknown knowledge model 'nope' invoked by decision 'd'",
    );
}

#[test]
fn binding_mismatches_name_the_parameter_and_the_invoker() {
    let source = r#"
decision_model M {
    knowledge {
        model m {
            parameters { a: int; b: int; }
            output int;
            logic expression "a + b"
        }
    }

    decisions {
        decision d {
            output int;
            logic invoke m { a: "1"; nope: "2" }
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0213 unknown parameter 'nope' bound by decision 'd'",
    );
    expect_diagnostic(
        &compilation,
        "E0213 decision 'd' does not bind parameter 'b' of knowledge model 'm'",
    );
}

#[test]
fn invalid_feel_expressions_error() {
    let source = r#"
decision_model M {
    decisions {
        decision d {
            output int;
            logic expression "1 +"
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0208 invalid FEEL expression on decision 'd': <ParserError> syntax error: 1 +",
    );
}

#[test]
fn conditional_feel_expressions_gate_clean() {
    // The rev-pinned dsntk parser accepts the full DMN FEEL conditional
    // grammar (the fork fix for dsntk-rs#14): bare-name conditions,
    // composite `and`/`not` conditions, nested conditionals, and string
    // branches all gate clean — and `diff` does not read as the `if`
    // keyword.
    let source = r#"
decision_model M {
    inputs { eligible: boolean; active: boolean; }
    decisions {
        decision d {
            output int;
            logic expression "if eligible then 1 else 2"
        }
        decision e {
            output int;
            logic expression "if eligible and active then 1 else 2"
        }
        decision f {
            output int;
            logic expression "if not eligible then 1 else 2"
        }
        decision g {
            output int;
            logic expression "if eligible then (if active then 1 else 2) else 3"
        }
        decision h {
            output string;
            logic expression "if eligible then \"x\" else \"y\""
        }
        decision i {
            output int;
            logic expression "diff + 1"
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    assert!(
        compilation.diagnostics.is_empty(),
        "conditional FEEL gates clean: {:?}",
        compilation.diagnostics
    );
}

#[test]
fn broken_conditionals_still_error() {
    // Closing the deferral must not turn the gate off: genuinely broken
    // conditional forms are real syntax errors (E0208).
    for expression in [
        "if eligible then 1",
        "if then 1 else 2",
        "if eligible then else 2",
    ] {
        let source = format!(
            r#"
decision_model M {{
    inputs {{ eligible: boolean; }}
    decisions {{
        decision d {{
            output int;
            logic expression "{expression}"
        }}
    }}
}}
"#
        );
        let compilation = compile(&source, &[], &[]);
        expect_diagnostic(
            &compilation,
            "E0208 invalid FEEL expression on decision 'd'",
        );
    }
}

#[test]
fn an_unprovided_decision_table_errors() {
    let source = r#"
decision_model M {
    decisions {
        decision d {
            output boolean;
            logic table "./missing.md"
        }
    }
}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(
        &compilation,
        "E0209 decision table \"./missing.md\" was not provided",
    );
}

#[test]
fn a_malformed_decision_table_errors() {
    let source = r#"
decision_model M {
    decisions {
        decision d {
            output boolean;
            logic table "./broken.md"
        }
    }
}
"#;
    let compilation = compile(
        source,
        &[("library.mox", DOMAIN)],
        &[("./broken.md", "no table here")],
    );
    expect_diagnostic(&compilation, "E0210 decision table \"./broken.md\":");
}

/// A table whose input clauses match nothing the decision requires.
#[test]
fn table_input_clauses_must_match_the_contract() {
    let table = "| U | nope |\n|:-:|:----:|\n|   | `i`  |\n| 1 | 1 |\n| 2 | 2 |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    decisions {
        decision d {
            output int;
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    expect_diagnostic(
        &compilation,
        "E0211 decision table \"./t.md\" input clause 'nope' is not an information-required input or decision of decision 'd'",
    );
    expect_diagnostic(
        &compilation,
        "E0211 decision table \"./t.md\" is missing input clause 'a' required by decision 'd'",
    );
}

/// The decision chain the required-decision column tests share: `a_rule`
/// has two named outputs, `c_rule` one, and `b_rule` information-requires
/// both plus the input `y`; `x` feeds the upstream decisions.
const CHAIN_MODEL: &str = r#"
decision_model M {
    inputs { x: int; y: int; }

    decisions {
        decision a_rule {
            outputs { amt: int; m: string; }
            logic table "./a.md"
        }
        decision c_rule {
            output int;
            logic table "./c.md"
        }
        decision b_rule {
            output int;
            logic table "./b.md"
        }
    }

    requirements {
        information {
            a_rule requires x;
            c_rule requires x;
            b_rule requires a_rule;
            b_rule requires c_rule;
            b_rule requires y;
        }
    }
}
"#;

const CHAIN_A: &str =
    "| U | x | amt | m |\n|:-:|:-:|:-:|:-:|\n|   | `i` | `o` | `o` |\n| 1 | - | x * 2 | \"ok\" |\n";
const CHAIN_C: &str = "| U | x | out |\n|:-:|:-:|:-:|\n|   | `i` | `o` |\n| 1 | - | x + 1 |\n";

/// Compiles [`CHAIN_MODEL`] with `b_rule`'s table using the given input
/// column headers (each rule cell `-`).
fn compile_chain(columns: &[&str]) -> DmnCompilation {
    let header = columns.join(" | ");
    let rule = vec!["-"; columns.len()].join(" | ");
    let markers = vec!["`i`"; columns.len()].join(" | ");
    let aligns = vec![":-:"; columns.len()].join("|");
    let table = format!(
        "| U | {header} | out |\n|:-:|{aligns}|:-:|\n|   | {markers} | `o` |\n| 1 | {rule} | 1 |\n"
    );
    compile(
        CHAIN_MODEL,
        &[],
        &[("./a.md", CHAIN_A), ("./c.md", CHAIN_C), ("./b.md", &table)],
    )
}

/// pherolang (crewbase upstream report): a table reads a required
/// decision's result as an input column — `<decision>.<output>` for a
/// multi-output decision, `<decision>` for a single-output one.
#[test]
fn table_input_columns_may_read_required_decisions() {
    let compilation = compile_chain(&["a_rule.amt", "a_rule.m", "c_rule", "y"]);
    assert!(
        compilation.diagnostics.is_empty(),
        "required-decision columns must compile clean: {:?}",
        compilation.diagnostics
    );
    assert!(compilation.model.is_some());
    // Required-decision columns are optional; the required input is not.
    let compilation = compile_chain(&["y"]);
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        compilation.diagnostics
    );
    let compilation = compile_chain(&["a_rule.amt"]);
    expect_diagnostic(
        &compilation,
        "E0211 decision table \"./b.md\" is missing input clause 'y' required by decision 'b_rule'",
    );
}

#[test]
fn misread_required_decision_columns_name_the_right_form() {
    let compilation = compile_chain(&["a_rule", "y"]);
    expect_diagnostic(
        &compilation,
        "E0211 decision table \"./b.md\" input clause 'a_rule' reads decision 'a_rule', which has several outputs; name one of 'a_rule.amt', 'a_rule.m'",
    );
    let compilation = compile_chain(&["c_rule.out", "y"]);
    expect_diagnostic(
        &compilation,
        "E0211 decision table \"./b.md\" input clause 'c_rule.out' reads an output of decision 'c_rule', which has one output; read it as 'c_rule'",
    );
    let compilation = compile_chain(&["a_rule.nope", "y"]);
    expect_diagnostic(
        &compilation,
        "E0211 decision table \"./b.md\" input clause 'a_rule.nope' names no output of decision 'a_rule'; it declares 'a_rule.amt', 'a_rule.m'",
    );
    let compilation = compile_chain(&["amt", "y"]);
    let diagnostic = expect_diagnostic(
        &compilation,
        "E0211 decision table \"./b.md\" input clause 'amt' is not an information-required input or decision of decision 'b_rule'",
    );
    assert_eq!(
        diagnostic.help.as_deref(),
        Some("did you mean 'a_rule.amt'?")
    );
    // `x` is an input, but `b_rule` does not require it.
    let compilation = compile_chain(&["x", "y"]);
    let diagnostic = expect_diagnostic(
        &compilation,
        "E0211 decision table \"./b.md\" input clause 'x' is not an information-required input or decision of decision 'b_rule'",
    );
    assert_eq!(diagnostic.help, None);
}

#[test]
fn table_output_clauses_must_match_the_contract() {
    let table =
        "| U | a | x | y |\n|:-:|:-:|:-:|:-:|\n|   | `i` | `o` | `o` |\n| 1 | 1 | 2 | 3 |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    decisions {
        decision d {
            output int;
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    // The anonymous `output int` pins the clause count only — the table's
    // column headers are documentation.
    expect_diagnostic(
        &compilation,
        "E0212 decision table \"./t.md\" has 2 output clauses but decision 'd' declares 1",
    );
}

#[test]
fn multi_output_tables_match_by_name() {
    let table =
        "| U | a | x | nope |\n|:-:|:-:|:-:|:----:|\n|   | `i` | `o` | `o` |\n| 1 | 1 | 2 | 3 |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    decisions {
        decision d {
            outputs { x: int; y: int; }
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    expect_diagnostic(
        &compilation,
        "E0212 decision table \"./t.md\" output clause 'nope' is not a declared output of decision 'd'",
    );
}

#[test]
fn annotation_columns_never_count_as_outputs() {
    let table = "| U | a | out | Note |\n|:-:|:-:|:---:|:----:|\n|   | `i` | `o` | `ann` |\n| 1 | 1 | 2 | prose |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    decisions {
        decision d {
            outputs { out: int; }
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    assert!(
        compilation.diagnostics.is_empty(),
        "annotations are not outputs: {:?}",
        compilation.diagnostics
    );
}

#[test]
fn missing_imports_error_with_the_evt_wording() {
    let source = r#"
import "nope.mox";

decision_model M {}
"#;
    let compilation = compile(source, &[], &[]);
    expect_diagnostic(&compilation, "imported file \"nope.mox\" was not provided");
}

// --- rule 14: the DMN → EVT emits edge ----------------------------------------

/// A minimal `.evt` contract source, compiled the way a host provides it.
const EVENT_DOMAIN: &str = r#"
package nz.example

enum ComplianceStatus {
    Compliant as "compliant" = 0
    NonCompliant as "non_compliant" = 1
}

class Employee {
    String id
}
"#;

fn event_contract(source: &str) -> (String, phero_ir::events::EventModel) {
    let compilation = phero_driver::compile_evt_str(
        "events.evt",
        source,
        &phero_driver::CompileInputs::from_domains(&[(
            "events.mox".to_string(),
            EVENT_DOMAIN.to_string(),
        )]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "test contract must compile clean: {:?}",
        compilation.diagnostics
    );
    (
        "events.evt".to_string(),
        compilation
            .model
            .expect("clean compile yields the contract artifact"),
    )
}

/// One emitting decision over a provided contract: the positive rule-14
/// shape every negative test below varies.
fn emitting_source() -> String {
    r#"
import "events.evt";

decision_model M {
    decisions {
        decision d {
            output boolean;
            emits {
                PayRunRecorded;
            }
        }
    }
}
"#
    .to_string()
}

#[test]
fn emits_resolve_against_the_provided_contracts() {
    let events = vec![event_contract(
        r#"
import "events.mox"

event PayRunRecorded version "1.0.0" {
    employeeId: String;
}
"#,
    )];
    let compilation = compile_with_events(&emitting_source(), &[], &[], &events);
    assert!(
        compilation.diagnostics.is_empty(),
        "the declared event resolves: {:?}",
        compilation.diagnostics
    );
    let model = compilation.model.as_ref().expect("clean compile");
    assert_eq!(model.decisions[0].emits.len(), 1);
    assert_eq!(model.decisions[0].emits[0].event, "PayRunRecorded");
    assert_eq!(model.decisions[0].emits[0].when, None);
}

#[test]
fn an_unknown_emitted_event_errors_with_did_you_mean() {
    let events = vec![event_contract(
        r#"
import "events.mox"

event PayRunRecorded version "1.0.0" {
    employeeId: String;
}
"#,
    )];
    let source = r#"
import "events.evt";

decision_model M {
    decisions {
        decision d {
            output boolean;
            emits {
                PayRunRecrded;
            }
        }
    }
}
"#;
    let compilation = compile_with_events(source, &[], &[], &events);
    let diagnostic = expect_diagnostic(
        &compilation,
        "E0215 unknown event 'PayRunRecrded' emitted by decision 'd'",
    );
    assert_eq!(
        diagnostic.help.as_deref(),
        Some("did you mean 'PayRunRecorded'?"),
        "the did-you-mean help names the declared event"
    );
}

#[test]
fn an_unknown_emitted_event_lists_the_declared_set() {
    let events = vec![event_contract(
        r#"
import "events.mox"

event PayRunRecorded version "1.0.0" {
    employeeId: String;
}

event PayRunReversed version "1.0.0" {
    employeeId: String;
}
"#,
    )];
    let source = emitting_source().replace("PayRunRecorded", "PayRunFiled");
    let compilation = compile_with_events(&source, &[], &[], &events);
    let diagnostic = expect_diagnostic(
        &compilation,
        "E0215 unknown event 'PayRunFiled' emitted by decision 'd'",
    );
    assert_eq!(
        diagnostic.help.as_deref(),
        Some("the event contracts declare: PayRunRecorded, PayRunReversed"),
    );
}

#[test]
fn an_evt_import_no_bucket_provides_is_rule_1() {
    // No events bucket: the `.evt` import resolves against neither bucket.
    let compilation = compile(&emitting_source(), &[], &[]);
    expect_diagnostic(
        &compilation,
        "imported file \"events.evt\" was not provided",
    );
}

#[test]
fn an_empty_bucket_lowers_emits_as_authored() {
    // The blessed loosely-coupled behavior: no contracts provided, no
    // `.evt` imports — the entries lower unchecked, and there is nothing
    // to error about.
    let source = r#"
decision_model M {
    decisions {
        decision d {
            output boolean;
            emits {
                WhateverWeLike when "flag";
                AlsoFine;
            }
        }
    }
}
"#;
    let compilation = compile_with_events(source, &[], &[], &[]);
    assert!(
        compilation.diagnostics.is_empty(),
        "an empty bucket is the plain behavior: {:?}",
        compilation.diagnostics
    );
    let model = compilation.model.as_ref().expect("clean compile");
    assert_eq!(model.decisions[0].emits.len(), 2);
    assert_eq!(model.decisions[0].emits[0].event, "WhateverWeLike");
    assert_eq!(model.decisions[0].emits[0].when.as_deref(), Some("flag"));
    assert_eq!(model.decisions[0].emits[1].event, "AlsoFine");
}

#[test]
fn a_malformed_when_feel_text_errors() {
    let events = vec![event_contract(
        r#"
import "events.mox"

event PayRunRecorded version "1.0.0" {
    employeeId: String;
}
"#,
    )];
    let source = r#"
import "events.evt";

decision_model M {
    decisions {
        decision d {
            output boolean;
            emits {
                PayRunRecorded when "(eligible";
            }
        }
    }
}
"#;
    let compilation = compile_with_events(source, &[], &[], &events);
    expect_diagnostic(
        &compilation,
        "E0208 invalid FEEL expression on decision 'd': <ParserError> syntax error: (eligible",
    );
}

/// A free FEEL name in an output entry (pherolang#508): the issue's
/// shape — a multi-word name no requirement brings into scope — would
/// evaluate to null, so the check rejects it with the rule and column.
#[test]
fn a_free_name_in_an_output_entry_errors() {
    let table = "| U | weeks_employed_12_months | awe | Source |\n|:-:|:-:|:-:|:-:|\n|   | `i` | `o` | `ann` |\n| 1 | >= 52 | Gross Earnings 12 Months / 52 | \"HA 2003 s5, s21\" |\n| 2 | < 52 | weeks_employed_12_months * 2 | none |\n";
    let source = r#"
decision_model M {
    inputs { weeks_employed_12_months: int; }

    decisions {
        decision awe_calculation_rule {
            output int;
            logic table "./awe.md"
        }
    }

    requirements {
        information { awe_calculation_rule requires weeks_employed_12_months; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./awe.md", table)]);
    expect_diagnostic(
        &compilation,
        "E0216 decision table \"./awe.md\" rule 1 output 'awe' reads unknown name 'Gross Earnings 12 Months",
    );
    let unknown = compilation
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.message.starts_with("E0216"))
        .count();
    assert_eq!(unknown, 1, "rule 2 reads only its required input");
}

/// A free name in an input entry (a unary test comparing against a value
/// the decision never requires).
#[test]
fn a_free_name_in_an_input_entry_errors() {
    let table =
        "| U | a | out |\n|:-:|:-:|:-:|\n|   | `i` | `o` |\n| 1 | > limit | 1 |\n| 2 | - | 2 |\n";
    let source = r#"
decision_model M {
    inputs { a: int; limit: int; }

    decisions {
        decision d {
            output int;
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    expect_diagnostic(
        &compilation,
        "E0216 decision table \"./t.md\" rule 1 input 'a' reads unknown name 'limit'; decision 'd' requires no such input, decision, or knowledge model",
    );
}

/// Every name a cell may read: required inputs, a required decision (bare
/// and through a path), a knowledge-required model, FEEL built-ins,
/// iteration variables, context keys, function parameters, filter items
/// and `?` — none of them is free.
#[test]
fn in_scope_names_in_table_cells_compile_clean() {
    let table = "| U | a | out |\n|:-:|:-:|:-:|\n|   | `i` | `o` |\n\
| 1 | > 10 | a * 2 + e.r |\n\
| 2 | [5..10] | m(a) |\n\
| 3 | 4 | min(a, 5) + count(for x in [1, 2] return x + a) |\n\
| 4 | 3 | {k: a, j: k + 1}.j |\n\
| 5 | 2 | (function(p) p + a)(1) |\n\
| 6 | 1 | sum([1, 2, 3][item > a]) |\n\
| 7 | - | if some y in [1] satisfies y > a then 1 else 0 |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    knowledge {
        model m {
            parameters { x: int; }
            output int;
            logic expression "x + 1"
        }
    }

    decisions {
        decision e {
            outputs { r: int; s: int; }
            logic expression "{r: a, s: a}"
        }
        decision d {
            output int;
            logic table "./t.md"
        }
    }

    requirements {
        information {
            e requires a;
            d requires a;
            d requires e;
        }
        knowledge { d invokes m; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    assert!(
        compilation.diagnostics.is_empty(),
        "in-scope cell names must compile clean: {:?}",
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| &diagnostic.message)
            .collect::<Vec<_>>()
    );
}

/// A knowledge model the decision does not knowledge-require is out of
/// the table's scope, like an input it does not information-require.
#[test]
fn an_unrequired_knowledge_model_in_a_cell_errors() {
    let table = "| U | a | out |\n|:-:|:-:|:-:|\n|   | `i` | `o` |\n| 1 | - | m(a) |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    knowledge {
        model m {
            parameters { x: int; }
            output int;
            logic expression "x + 1"
        }
    }

    decisions {
        decision d {
            output int;
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    expect_diagnostic(
        &compilation,
        "E0216 decision table \"./t.md\" rule 1 output 'out' reads unknown name 'm'",
    );
}

/// A cell that is not valid FEEL fails the compile instead of failing
/// only at evaluation.
#[test]
fn an_unparsable_cell_errors() {
    let table = "| U | a | out |\n|:-:|:-:|:-:|\n|   | `i` | `o` |\n| 1 | - | a + * 2 |\n";
    let source = r#"
decision_model M {
    inputs { a: int; }

    decisions {
        decision d {
            output int;
            logic table "./t.md"
        }
    }

    requirements {
        information { d requires a; }
    }
}
"#;
    let compilation = compile(source, &[], &[("./t.md", table)]);
    expect_diagnostic(
        &compilation,
        "E0208 invalid FEEL expression in decision table \"./t.md\" rule 1 output 'out':",
    );
}
