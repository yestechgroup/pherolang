//! `pherolang` CLI tests: `.cmmn` case-management files.

use crate::support::*;

const CMMN_DOMAIN: &str = "package lending\n\nclass Borrower {\n    String name\n}\n";

const GOOD_CMMN: &str = r#"import "cmmn-domain.mox"

case Loan {
    roles {
        role analyst;
    }
    case_file {
        Borrower[0..1] borrower;
    }
    task Verify {
        performer: analyst;
    }
    milestone Ready {
        entry on Verify.complete;
    }
}
"#;

const BROKEN_CMMN: &str = r#"import "cmmn-domain.mox"

case Loan {
    case_file {
        Borrower borrower;
    }
    milestone Ready {
        entry on borrower.explode;
    }
}
"#;

fn verify_case_artifact(json: &str) {
    let case_model = phero_ir::cmmn::CmmnModel::from_json(json).expect("file is CmmnModel JSON");
    assert_eq!(
        case_model.format_version,
        phero_ir::cmmn::CMMN_MODEL_FORMAT_VERSION
    );
    assert_eq!(case_model.cases.len(), 1);
    assert_eq!(case_model.cases[0].name, "Loan");
    assert_eq!(case_model.cases[0].plan_items.len(), 2);
}

fn cmmn() -> SurfaceCase {
    SurfaceCase {
        prereqs: &[("cmmn-domain.mox", CMMN_DOMAIN)],
        good_name: "good.cmmn",
        good_source: GOOD_CMMN,
        canonical_fixture: Some("tests/conformance/cmmn/lending.cmmn"),
        // The lending design's `assess` is abstract, so the canonical
        // fixture carries the E0635 warning (pherolang#465) on stderr.
        assert_stderr_empty: false,
        broken_name: "broken.cmmn",
        broken_source: BROKEN_CMMN,
        broken_fragments: &[(
            "unknown transition 'explode' on case-file item 'borrower' in case 'Loan'",
            "stderr was: ",
        )],
        broken_path_fragment: "broken.cmmn",
        broken_path_noun: "case file",
        dangling: Some((
            "dangling.cmmn",
            "import \"missing-domain.mox\"\n\ncase C {}\n",
        )),
        artifact: Some(ArtifactCase {
            out_name: "good.cmmn.json",
            read_message: "read case IR output",
            verify: verify_case_artifact,
        }),
        fmt: Some(FmtCase {
            messy: Some("import  \"cmmn-domain.mox\"\n\n\ncase   Loan { roles { role  analyst ; } task Verify { performer:  analyst } }\n\n\n"),
            messy_name: "fmt_cmmn.cmmn",
            write_prereqs: true,
            prefix: Some((
                "import \"cmmn-domain.mox\"\n\ncase Loan {\n    roles {\n        role analyst;\n    }\n",
                "canonical case layout: ",
            )),
            suffix: None,
            pins_stderr_on_first_fmt: true,
            read_message: "read formatted case file",
            fixpoint: FixpointAssert::ContentEq("formatting must be a fixpoint; stderr: "),
        }),
    }
}

#[test]
fn check_succeeds_on_cmmn_conformance_fixture() {
    check_succeeds(&cmmn(), InputSource::CanonicalFixture);
}

#[test]
fn check_fails_on_broken_cmmn_file_with_cmmn_path_in_output() {
    check_fails_on_broken(&cmmn());
}

#[test]
fn missing_cmmn_import_file_is_a_clean_error() {
    missing_import_file_is_a_clean_error(&cmmn());
}

#[test]
fn ir_cmmn_file_writes_case_model_artifact() {
    ir_writes_artifact(&cmmn(), InputSource::ScratchGood);
}

#[test]
fn fmt_cmmn_files_rewrites_in_place_and_check_then_passes() {
    fmt_rewrites_in_place_and_check_then_passes(&cmmn());
}

/// SK3 characterization: the `.cmmn` decision pass reports the pinned
/// missing-import message (the four-bucket pass runs first, so a `.dmn`
/// miss is the only miss here).
#[test]
fn missing_cmmn_import_error_text_is_pinned() {
    let path = write_source(
        "exact-missing.cmmn",
        "import \"missing-decisions.dmn\"\n\ncase C {\n    stage S {}\n}\n",
    );
    let output = pherolang()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("run pherolang check");
    assert_eq!(output.status.code(), Some(1));
    let expected = format!(
        "error: cannot read imported file {} (imported by {})\n",
        scratch_dir().join("missing-decisions.dmn").display(),
        path.display()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr).as_ref(), expected);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

/// `artifact check --against` (CM7, pherolang#431): the support case
/// artifact against itself is unchanged; a copy with a breaking change and
/// an unchanged major fails naming CV6, and with a major bump passes while
/// still reporting the classification.
#[test]
fn artifact_check_against_classifies_case_compatibility() {
    let old = workspace_root().join("examples/artifacts/support.cmmn.json");
    let text = std::fs::read_to_string(&old).expect("support case artifact");

    let same = pherolang()
        .args([
            "artifact",
            "check",
            old.to_str().unwrap(),
            "--against",
            old.to_str().unwrap(),
        ])
        .output()
        .expect("run pherolang artifact check");
    assert!(
        same.status.success(),
        "{}",
        String::from_utf8_lossy(&same.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&same.stdout),
        format!(
            "case RefundDesk 1.0.0 -> 1.0.0: unchanged\nOK {}\n",
            old.display()
        )
    );

    // Drop the `required` flag-less `Escalate` item: a removal is breaking.
    let mut model = phero_ir::cmmn::CmmnModel::from_json(&text).expect("deserialize");
    model.cases[0]
        .plan_items
        .retain(|item| item.name != "Escalate");
    model.cases[0].version = Some("1.1.0".to_string());
    let breaking = write_source(
        "support-1.1.0.cmmn.json",
        &model.to_json_pretty().expect("serialize"),
    );
    let output = pherolang()
        .args([
            "artifact",
            "check",
            breaking.to_str().unwrap(),
            "--against",
            old.to_str().unwrap(),
        ])
        .output()
        .expect("run pherolang artifact check");
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("case RefundDesk 1.0.0 -> 1.1.0: breaking\n")
            && stdout.contains("  CV1 breaking: plan item 'Escalate' was removed or renamed\n"),
        "stdout was: {stdout}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("a breaking change under an unchanged major version (1.0.0 -> 1.1.0)")
            && stderr.contains("(CV6)"),
        "stderr was: {stderr}"
    );

    model.cases[0].version = Some("2.0.0".to_string());
    let bumped = write_source(
        "support-2.0.0.cmmn.json",
        &model.to_json_pretty().expect("serialize"),
    );
    let output = pherolang()
        .args([
            "artifact",
            "check",
            bumped.to_str().unwrap(),
            "--against",
            old.to_str().unwrap(),
        ])
        .output()
        .expect("run pherolang artifact check");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `--against` reads a design artifact's owned cases (CM1 + CM7).
#[test]
fn artifact_check_against_reads_owned_cases_of_a_design() {
    let design = workspace_root().join("examples/artifacts/support.ddd.json");
    let output = pherolang()
        .args([
            "artifact",
            "check",
            design.to_str().unwrap(),
            "--against",
            workspace_root()
                .join("examples/artifacts/support.cmmn.json")
                .to_str()
                .unwrap(),
        ])
        .output()
        .expect("run pherolang artifact check");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout)
        .starts_with("case RefundDesk 1.0.0 -> 1.0.0: unchanged\n"));
}
