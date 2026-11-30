//! `pherolang` CLI tests: multi.

use crate::support::*;

// --- multi-file and directory inputs ------------------------------------------

const MULTI_A: &str = "package alpha\n\nclass Book { String title }\n";
const MULTI_B: &str = "package beta\n\nclass Shelf { refers alpha.Book[] links }\n";

#[test]
fn check_accepts_multiple_files_and_reports_per_file() {
    let a = write_source("multi_a.mox", MULTI_A);
    let b = write_source("multi_b.mox", MULTI_B);
    let output = pherolang()
        .args(["check", b.to_str().unwrap(), a.to_str().unwrap()])
        .output()
        .expect("run pherolang check");
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    // One OK line per file, in sorted-path order (not argument order).
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("OK {}\nOK {}\n", a.display(), b.display())
    );
    assert!(String::from_utf8_lossy(&output.stderr).is_empty());
}

#[test]
fn check_multiple_files_renders_the_failing_file_diagnostics() {
    let good = write_source("multi_good.mox", MULTI_A);
    // Uniquely named class: a shared bare name (like `Book`) would be
    // ambiguous across packages in a multi-file compile.
    let bad = write_source(
        "multi_bad.mox",
        "package demo\n\nclass Widget { Widget w }\n",
    );
    let output = pherolang()
        .args(["check", good.to_str().unwrap(), bad.to_str().unwrap()])
        .output()
        .expect("run pherolang check");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("feature 'w' has class type 'Widget'"),
        "stderr was: {stderr}"
    );
    assert!(
        stderr.contains("multi_bad.mox"),
        "the failing file's path must name the report: {stderr}"
    );
}

#[test]
fn ir_accepts_multiple_files_and_emits_one_model() {
    let a = write_source("ir_multi_a.mox", MULTI_A);
    let b = write_source("ir_multi_b.mox", MULTI_B);
    let output = pherolang()
        .args(["ir", a.to_str().unwrap(), b.to_str().unwrap()])
        .output()
        .expect("run pherolang ir");
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let model = phero_ir::Model::from_json(&String::from_utf8_lossy(&output.stdout))
        .expect("phero-ir JSON");
    assert_eq!(model.packages.len(), 2);
    assert_eq!(model.packages[0].name, "alpha");
    assert_eq!(model.packages[1].name, "beta");
    let links = &model.packages[1].classes[0].features[0];
    assert_eq!(
        links.type_,
        phero_ir::TypeRef::Class {
            package: "alpha".to_string(),
            name: "Book".to_string(),
        }
    );
}

#[test]
fn directory_arguments_expand_recursively_in_sorted_order() {
    // Creation order is the reverse of the sorted path order, pinning that
    // the scan — not the filesystem — decides package order. Non-`.mox`
    // files are ignored.
    let dir = scratch_dir().join(format!("scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("nested")).expect("create nested dir");
    std::fs::write(dir.join("z.mox"), "package zed\n\nclass Zed { int x }").expect("write z.mox");
    std::fs::write(dir.join("nested/a.mox"), MULTI_A).expect("write nested/a.mox");
    std::fs::write(dir.join("ignored.txt"), "not a model").expect("write txt");
    std::fs::write(dir.join("ignored.actor"), "actors X { actor A }").expect("write actor");

    let output = pherolang()
        .args(["ir", dir.to_str().unwrap()])
        .output()
        .expect("run pherolang ir on a directory");
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let model = phero_ir::Model::from_json(&String::from_utf8_lossy(&output.stdout))
        .expect("phero-ir JSON");
    let names: Vec<&str> = model.packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["alpha", "zed"], "sorted-path package order");
}

#[test]
fn directory_scan_covers_non_mox_surfaces() {
    let dir = scratch_dir().join(format!("empty-scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    std::fs::write(dir.join("notes.txt"), "nothing to compile").expect("write txt");
    std::fs::write(dir.join("flow.ifml"), "view \"Home\" {\n}\n").expect("write ifml");

    // A directory with no `.mox` at all still checks its other surfaces;
    // unsupported extensions are ignored.
    let output = pherolang()
        .args(["check", dir.to_str().unwrap()])
        .output()
        .expect("run pherolang check on a .mox-less directory");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("flow.ifml"), "stdout was: {stdout}");
}

#[test]
fn directory_without_any_model_files_is_a_clean_error() {
    let dir = scratch_dir().join(format!("no-models-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    std::fs::write(dir.join("notes.txt"), "nothing to compile").expect("write txt");

    let output = pherolang()
        .args(["check", dir.to_str().unwrap()])
        .output()
        .expect("run pherolang check on a model-less directory");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no model files found"),
        "stderr was: {stderr}"
    );
    assert!(stderr.contains("no-models"), "stderr was: {stderr}");
}

#[test]
fn gen_rust_accepts_multiple_files() {
    let a = write_source("gen_multi_a.mox", MULTI_A);
    let b = write_source("gen_multi_b.mox", MULTI_B);
    let out = scratch_dir().join(format!("gen-multi-out-{}", std::process::id()));
    let output = pherolang()
        .args([
            "gen",
            "rust",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("run pherolang gen rust");
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let models = std::fs::read_to_string(out.join("models.rs")).expect("models.rs written");
    assert!(models.contains("pub struct Book"));
    assert!(models.contains("pub struct Shelf"));
}

// --- explicit lists dispatch per extension (pherolang#459) -------------------

const LIST_MOX: &str = "package nz.example.m\nclass Thing {\n    id readonly String thingId\n}\n";

fn list_actor(policy: &str, actor: &str, capability: &str) -> String {
    format!(
        "import \"m.mox\"\nactors {policy} {{\n    actor {actor}\n    capability {capability} on Thing\n    grant {actor} {{\n        permit {capability}\n    }}\n}}\n"
    )
}

fn check_list(files: &[&std::path::Path]) -> std::process::Output {
    pherolang()
        .arg("check")
        .args(files)
        .output()
        .expect("run pherolang check")
}

fn ok_lines(output: &std::process::Output) -> std::collections::BTreeSet<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("OK ").map(str::to_string))
        .collect()
}

#[test]
fn check_an_explicit_list_of_actor_files_dispatches_each() {
    write_source("m.mox", LIST_MOX);
    let one = write_source("one.actor", &list_actor("One", "Reader", "ReadThing"));
    let two = write_source("two.actor", &list_actor("Two", "Writer", "WriteThing"));
    let output = check_list(&[&one, &two]);
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        ok_lines(&output),
        [one.display().to_string(), two.display().to_string()].into()
    );
}

#[test]
fn check_a_mixed_list_compiles_each_surface_against_the_listed_domains() {
    let m = write_source("m.mox", LIST_MOX);
    let one = write_source("one.actor", &list_actor("One", "Reader", "ReadThing"));
    let output = check_list(&[&m, &one]);
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        ok_lines(&output),
        [m.display().to_string(), one.display().to_string()].into()
    );
}

/// The `.mox` files of a mixed list still form one union: `multi_b` uses
/// `alpha.Book` and `uses` uses `Shelf` by bare name.
#[test]
fn check_a_mixed_list_keeps_the_domain_union() {
    let a = write_source("multi_a.mox", MULTI_A);
    let b = write_source("multi_b.mox", MULTI_B);
    let c = write_source(
        "uses.mox",
        "package gamma\n\nclass Library { refers Shelf[] shelves }\n",
    );
    write_source("m.mox", LIST_MOX);
    let one = write_source("one.actor", &list_actor("One", "Reader", "ReadThing"));
    let output = check_list(&[&a, &b, &c, &one]);
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(ok_lines(&output).len(), 4);
}

#[test]
fn check_a_list_with_an_unknown_extension_names_it() {
    let m = write_source("m.mox", LIST_MOX);
    let notes = write_source("notes.txt", "not a model\n");
    let output = check_list(&[&m, &notes]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!("cannot check {}", notes.display()))
            && stderr.contains(".mox, ")
            && !stderr.contains("missing `package` declaration"),
        "stderr: {stderr}"
    );
}

#[test]
fn ir_refuses_a_list_that_is_not_all_mox_by_name() {
    write_source("m.mox", LIST_MOX);
    let one = write_source("one.actor", &list_actor("One", "Reader", "ReadThing"));
    let two = write_source("two.actor", &list_actor("Two", "Writer", "WriteThing"));
    let output = pherolang()
        .args(["ir", one.to_str().unwrap(), two.to_str().unwrap()])
        .output()
        .expect("run pherolang ir");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("only when all are `.mox`") && stderr.contains("one.actor"),
        "stderr: {stderr}"
    );
}

/// Directory mode and the explicit list of the same files give the same
/// per-file verdicts (pherolang#459).
#[test]
fn check_a_directory_and_its_file_list_agree() {
    let dir = workspace_root().join("examples/support");
    let by_dir = pherolang()
        .args(["check", dir.to_str().unwrap()])
        .output()
        .expect("run pherolang check <dir>");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .expect("read examples/support")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .and_then(phero_driver::SurfaceKind::of_extension)
                .is_some()
        })
        .collect();
    files.sort();
    assert!(files.len() > 2, "the fixture has several surfaces");
    let refs: Vec<&std::path::Path> = files.iter().map(std::path::PathBuf::as_path).collect();
    let by_list = check_list(&refs);
    assert_eq!(
        by_dir.status.code(),
        by_list.status.code(),
        "dir stderr: {:?}\nlist stderr: {:?}",
        String::from_utf8_lossy(&by_dir.stderr),
        String::from_utf8_lossy(&by_list.stderr)
    );
    assert!(by_dir.status.success());
    assert_eq!(ok_lines(&by_dir), ok_lines(&by_list));
}
