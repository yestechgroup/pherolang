//! `pherolang` CLI tests: evt.

use crate::support::*;

// --- `.evt` event-contract files -----------------------------------------------

const EVT_DOMAIN: &str = r#"package demo

enum Status {
    Draft as "D" = 0
}

class Order {
    String orderId
    int total
    Status status
}
"#;

const GOOD_EVT: &str = r#"import "evt-domain.mox"

event OrderPlaced version "1.0.0" {
    orderId: String;
    total: int;
    status: Status;
}

event OrderCancelled {}

channel orders {
    publishes OrderPlaced;
    publishes OrderCancelled;
}

subscription billing {
    events [ OrderPlaced OrderCancelled ]
    consumer billing_service
}
"#;

const BROKEN_EVT: &str = r#"import "evt-domain.mox"

event OrderPlaced {
    total: Mystery;
}

channel orders {
    publishes OrderDeleted;
}
"#;

fn verify_event_artifact(json: &str) {
    let event_model =
        phero_ir::events::EventModel::from_json(json).expect("file is EventModel JSON");
    assert_eq!(
        event_model.format_version,
        phero_ir::events::EVENT_MODEL_FORMAT_VERSION
    );
    assert_eq!(event_model.events.len(), 2);
    assert_eq!(event_model.events[0].version.as_deref(), Some("1.0.0"));
    assert_eq!(event_model.channels.len(), 1);
    assert_eq!(event_model.subscriptions.len(), 1);
}

fn evt() -> SurfaceCase {
    SurfaceCase {
        prereqs: &[("evt-domain.mox", EVT_DOMAIN)],
        good_name: "good.evt",
        good_source: GOOD_EVT,
        canonical_fixture: None,
        assert_stderr_empty: true,
        broken_name: "broken.evt",
        broken_source: BROKEN_EVT,
        broken_fragments: &[
            ("unknown type 'Mystery'", "stderr was: "),
            (
                "unknown event 'OrderDeleted' on channel 'orders'",
                "stderr was: ",
            ),
        ],
        broken_path_fragment: "broken.evt",
        broken_path_noun: "contract file",
        dangling: Some((
            "dangling.evt",
            "import \"missing-domain.mox\"\n\nevent Ping {}\n",
        )),
        artifact: Some(ArtifactCase {
            out_name: "good.evt.json",
            read_message: "read event IR output",
            verify: verify_event_artifact,
        }),
        fmt: Some(FmtCase {
            messy: Some("import  \"evt-domain.mox\"\n\n\nevent   OrderPlaced  version  \"1.0.0\"  { orderId : String ; }\n\n\n"),
            messy_name: "fmt_evt.evt",
            write_prereqs: false,
            prefix: Some((
                "import \"evt-domain.mox\"\n\nevent OrderPlaced version \"1.0.0\" {\n    orderId: String;\n",
                "canonical contract layout: ",
            )),
            suffix: None,
            pins_stderr_on_first_fmt: true,
            read_message: "read formatted contract file",
            fixpoint: FixpointAssert::StdoutEmpty("fmt output must be a fixpoint: "),
        }),
    }
}

#[test]
fn check_succeeds_on_evt_pair() {
    check_succeeds(&evt(), InputSource::ScratchGood);
}

#[test]
fn check_fails_on_broken_evt_file_with_evt_path_in_output() {
    check_fails_on_broken(&evt());
}

#[test]
fn missing_evt_import_file_is_a_clean_error() {
    missing_import_file_is_a_clean_error(&evt());
}

#[test]
fn ir_evt_file_writes_event_model_artifact() {
    ir_writes_artifact(&evt(), InputSource::ScratchGood);
}

#[test]
fn fmt_evt_files_rewrites_in_place_and_check_then_passes() {
    fmt_rewrites_in_place_and_check_then_passes(&evt());
}

/// `artifact check --against` on event contracts (pherolang#462): the
/// support contract against itself is unchanged; dropping a payload field
/// under a minor bump fails naming EVC4, and a major bump passes while
/// still reporting the classification. A case artifact is no baseline for
/// an event contract.
#[test]
fn artifact_check_against_classifies_event_compatibility() {
    let old = workspace_root().join("examples/artifacts/support.evt.json");
    let text = std::fs::read_to_string(&old).expect("support event artifact");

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
    let stdout = String::from_utf8_lossy(&same.stdout);
    assert!(
        stdout.contains("event RefundRequested 1.1.0 -> 1.1.0: unchanged\n"),
        "stdout was: {stdout}"
    );

    let mut model = phero_ir::events::EventModel::from_json(&text).expect("deserialize");
    let requested = model
        .events
        .iter_mut()
        .find(|event| event.name == "RefundRequested")
        .expect("RefundRequested");
    requested.fields.retain(|field| field.name != "refundCents");
    requested.version = Some("1.2.0".to_string());
    let breaking = write_source(
        "support-1.2.0.evt.json",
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
        stdout.contains("event RefundRequested 1.1.0 -> 1.2.0: breaking\n")
            && stdout.contains("  EVC2 breaking: field 'refundCents' removed\n"),
        "stdout was: {stdout}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("a breaking change under an unchanged major version (1.1.0 -> 1.2.0)")
            && stderr.contains("(EVC4)"),
        "stderr was: {stderr}"
    );

    let requested = model
        .events
        .iter_mut()
        .find(|event| event.name == "RefundRequested")
        .expect("RefundRequested");
    requested.version = Some("2.0.0".to_string());
    let bumped = write_source(
        "support-2.0.0.evt.json",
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

    let case = workspace_root().join("examples/artifacts/support.cmmn.json");
    let mixed = pherolang()
        .args([
            "artifact",
            "check",
            case.to_str().unwrap(),
            "--against",
            old.to_str().unwrap(),
        ])
        .output()
        .expect("run pherolang artifact check");
    assert!(!mixed.status.success());
    assert!(
        String::from_utf8_lossy(&mixed.stderr)
            .contains("`--against` compares cases or event contracts"),
        "{}",
        String::from_utf8_lossy(&mixed.stderr)
    );
}

#[test]
fn a_parent_and_a_sibling_import_of_one_file_name_stay_distinct() {
    // `../m.mox` and `m.mox` are two files. From the contract's own
    // directory the lexical match once dropped the leading `..` and resolved
    // both to the first one.
    let outer = scratch_dir();
    let inner = outer.join("inner");
    std::fs::create_dir_all(&inner).expect("inner directory");
    std::fs::write(
        outer.join("m.mox"),
        "package outer\n\nclass Outer { String x }\n",
    )
    .unwrap();
    std::fs::write(
        inner.join("m.mox"),
        "package inner\n\nclass Inner { String x }\n",
    )
    .unwrap();
    std::fs::write(
        inner.join("e.evt"),
        "import \"../m.mox\"\nimport \"m.mox\"\n\nevent E {\n    a: Outer;\n    b: Inner;\n}\n",
    )
    .unwrap();
    for (directory, file) in [(&inner, "e.evt"), (&outer, "inner/e.evt")] {
        let output = pherolang()
            .current_dir(directory)
            .args(["check", file])
            .output()
            .expect("run pherolang");
        assert!(
            output.status.success(),
            "{file}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
