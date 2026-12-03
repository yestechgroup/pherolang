//! `pherolang` CLI tests: `.rosetta` as a surface (RN10, ADR 0012 D7).

use std::path::PathBuf;

use crate::support::*;

/// A two-file Rune project in a fresh scratch directory: `main.rosetta`
/// imports `dep.rosetta`'s namespace, and an unrelated `other.rosetta` sits
/// next to them.
fn rune_project() -> PathBuf {
    let dir = scratch_dir();
    std::fs::write(
        dir.join("main.rosetta"),
        "namespace demo.main\nimport demo.dep.*\n\ntype Trade:\n\tleg Leg (1..1)\n",
    )
    .expect("write main");
    std::fs::write(
        dir.join("dep.rosetta"),
        "namespace demo.dep\n\ntype Leg:\n\tnotional number (1..1)\n",
    )
    .expect("write dep");
    std::fs::write(
        dir.join("other.rosetta"),
        "namespace demo.other\n\ntype Other:\n\tx int (1..1)\n",
    )
    .expect("write other");
    dir
}

fn model_files(stdout: &[u8]) -> Vec<String> {
    let model: serde_json::Value = serde_json::from_slice(stdout).expect("model JSON");
    assert_eq!(
        model["formatVersion"],
        phero_ir::rune::RUNE_MODEL_FORMAT_VERSION
    );
    model["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["name"].as_str().expect("name").to_string())
        .collect()
}

#[test]
fn check_and_ir_compile_a_rosetta_file_with_its_namespace_closure() {
    let dir = rune_project();
    let main = dir.join("main.rosetta");
    let check = pherolang()
        .args(["check", main.to_str().unwrap()])
        .output()
        .expect("run check");
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&check.stdout),
        format!("OK {}\n", main.display())
    );

    let ir = pherolang()
        .args(["ir", main.to_str().unwrap()])
        .output()
        .expect("run ir");
    assert!(ir.status.success());
    let files = model_files(&ir.stdout);
    assert!(files.contains(&main.display().to_string()), "{files:?}");
    assert!(
        files.contains(&dir.join("dep.rosetta").display().to_string()),
        "the imported namespace's file resolves: {files:?}"
    );
    assert!(
        !files.contains(&dir.join("other.rosetta").display().to_string()),
        "an unrelated sibling is not resolved: {files:?}"
    );
}

#[test]
fn ir_over_several_rosetta_files_resolves_exactly_those() {
    let dir = rune_project();
    let other = dir.join("other.rosetta");
    let dep = dir.join("dep.rosetta");
    let ir = pherolang()
        .args(["ir", other.to_str().unwrap(), dep.to_str().unwrap()])
        .output()
        .expect("run ir");
    assert!(
        ir.status.success(),
        "{}",
        String::from_utf8_lossy(&ir.stderr)
    );
    let files = model_files(&ir.stdout);
    assert!(files.contains(&other.display().to_string()));
    assert!(files.contains(&dep.display().to_string()));
    assert!(!files.contains(&dir.join("main.rosetta").display().to_string()));
}

#[test]
fn a_resolution_error_fails_check_with_the_rune_code() {
    let path = write_source(
        "broken_ref.rosetta",
        "namespace demo.broken\n\ntype A:\n\tx Missing (1..1)\n",
    );
    let output = pherolang()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("run check");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(phero_diagnostics::E_RUNE_UNKNOWN_SYMBOL),
        "{stderr}"
    );
}

#[test]
fn a_directory_check_includes_rosetta_files() {
    let dir = rune_project();
    let output = pherolang()
        .args(["check", dir.to_str().unwrap()])
        .output()
        .expect("run check");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for name in ["main.rosetta", "dep.rosetta", "other.rosetta"] {
        assert!(stdout.contains(name), "{name} was not checked: {stdout}");
    }
}

#[test]
fn fmt_formats_a_rosetta_file_in_place_and_check_then_passes() {
    let dir = rune_project();
    let main = dir.join("main.rosetta");
    std::fs::write(
        &main,
        "namespace demo.main\nimport demo.dep.*\n\ntype   Trade :\n\tleg   Leg ( 1..1 )\n",
    )
    .expect("write an unformatted file");
    let check = pherolang()
        .args(["fmt", "--check", main.to_str().unwrap()])
        .output()
        .expect("run fmt --check");
    assert!(!check.status.success(), "an unformatted file fails --check");

    let format = pherolang()
        .args(["fmt", dir.to_str().unwrap()])
        .output()
        .expect("run fmt");
    assert!(
        format.status.success(),
        "{}",
        String::from_utf8_lossy(&format.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&main).unwrap(),
        "namespace demo.main\nimport demo.dep.*\n\ntype Trade:\n    leg Leg (1..1)\n"
    );
    let again = pherolang()
        .args(["fmt", "--check", dir.to_str().unwrap()])
        .output()
        .expect("run fmt --check");
    assert!(
        again.status.success(),
        "{}",
        String::from_utf8_lossy(&again.stdout)
    );
}

/// The `ir` artifact of a `.rosetta` file is the versioned `RuneModel`
/// (RN19), which `artifact check` recognizes by its root shape.
#[test]
fn artifact_check_recognizes_the_rune_model() {
    let dir = rune_project();
    let main = dir.join("main.rosetta");
    let ir = pherolang()
        .args(["ir", main.to_str().unwrap()])
        .output()
        .expect("run ir");
    assert!(
        ir.status.success(),
        "{}",
        String::from_utf8_lossy(&ir.stderr)
    );
    let artifact = dir.join("main.json");
    std::fs::write(&artifact, &ir.stdout).expect("write artifact");
    let check = pherolang()
        .args(["artifact", "check", artifact.to_str().unwrap()])
        .output()
        .expect("run artifact check");
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&check.stdout),
        format!("OK {}\n", artifact.display())
    );
}

/// `ir --exact` is the former `sigil model`: over a conformance case's files
/// it emits exactly the case's golden model (the harness adds only its
/// `syntaxDiagnostics` key), so the oracle comparison can run on `pherolang`.
#[test]
fn ir_exact_reproduces_a_conformance_case_model() {
    for case in ["model/basic", "resolution/errors"] {
        let dir = workspace_root().join("tests/rune/conformance").join(case);
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .expect("case directory")
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().to_string_lossy().into_owned();
                name.ends_with(".rosetta").then_some(name)
            })
            .collect();
        files.sort();
        let output = pherolang()
            .arg("ir")
            .arg("--exact")
            .args(&files)
            .current_dir(&dir)
            .output()
            .expect("run ir --exact");
        let model: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("ir --exact emits the model");
        let mut expected: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("expected.json")).expect("expected.json"),
        )
        .expect("golden JSON");
        expected
            .as_object_mut()
            .expect("golden object")
            .remove("syntaxDiagnostics");
        assert_eq!(model, expected, "{case}");
        let has_errors = model["diagnostics"]
            .as_array()
            .is_some_and(|diagnostics| diagnostics.iter().any(|d| d["severity"] == "error"));
        assert_eq!(
            output.status.success(),
            !has_errors,
            "{case}: a resolution error still emits the model, and exits 1"
        );
    }
}
