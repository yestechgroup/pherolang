//! `pherolang highlight` black-box tests: the JSON/HTML encodings, stdin,
//! directory output, and the usage/exit-code contract.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use crate::support::*;

fn run(args: &[&str]) -> Output {
    pherolang()
        .arg("highlight")
        .args(args)
        .output()
        .expect("run pherolang highlight")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn json_is_the_default_and_carries_the_contract() {
    let path = write_source("highlight_basic.mox", GOOD);
    let output = run(&[path.to_str().expect("utf-8 path")]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("stdout is JSON");
    assert_eq!(json["formatVersion"], 1);
    assert_eq!(json["surface"], "mox");
    assert_eq!(json["degraded"], false);
    assert!(json["sourceHash"]
        .as_str()
        .expect("sourceHash is a string")
        .starts_with("sha256:"));
    let spans = json["spans"].as_array().expect("spans is an array");
    assert!(!spans.is_empty());
    assert!(spans.iter().any(|span| span["class"] == "keyword"));
}

#[test]
fn html_is_a_deterministic_classed_fragment() {
    let path = write_source("highlight_html.mox", GOOD);
    let output = run(&[path.to_str().expect("utf-8 path"), "--format", "html"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let html = stdout(&output);
    assert!(html.contains("<pre class=\"pherolang-highlight\">"));
    assert!(html.contains("<code class=\"language-mox\">"));
    assert!(html.contains("hl-keyword"));
    assert!(!html.contains("<script>"));
}

#[test]
fn stdin_requires_a_surface() {
    let mut child = pherolang()
        .args(["highlight", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn highlight");
    // The command refuses before it reads stdin, so it may exit before the
    // write lands: a broken pipe here is that refusal, not a failure.
    if let Err(error) = child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(GOOD.as_bytes())
    {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe,
            "write stdin: {error}"
        );
    }
    let output = child.wait_with_output().expect("wait");
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--surface"));
}

#[test]
fn stdin_is_lenient_by_default_and_never_fails() {
    let mut child = pherolang()
        .args(["highlight", "-", "--surface", "mox"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn highlight");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(b"class Book {")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait");
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let json: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("stdout is JSON");
    assert_eq!(json["degraded"], true);
    assert!(!json["spans"].as_array().expect("spans").is_empty());
}

#[test]
fn several_inputs_require_an_output_directory() {
    let one = write_source("highlight_multi_one.mox", GOOD);
    let two = write_source("highlight_multi_two.mox", GOOD);
    let output = run(&[
        one.to_str().expect("utf-8 path"),
        two.to_str().expect("utf-8 path"),
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--output"));
}

#[test]
fn directory_input_writes_one_artifact_per_file() {
    let dir = scratch_dir().join("highlight_tree");
    std::fs::create_dir_all(&dir).expect("create tree");
    std::fs::write(dir.join("a.mox"), GOOD).expect("write a");
    std::fs::write(dir.join("b.mox"), GOOD).expect("write b");
    let out = scratch_dir().join("highlight_out");
    let output = run(&[
        dir.to_str().expect("utf-8 path"),
        "--output",
        out.to_str().expect("utf-8 path"),
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    for input in [dir.join("a.mox"), dir.join("b.mox")] {
        let expected = mirrored_output(&out, &input, "json");
        assert!(expected.is_file(), "missing {}", expected.display());
    }
}

fn mirrored_output(out: &Path, input: &Path, extension: &str) -> PathBuf {
    let suffixed = format!("{}.{extension}", input.display());
    let mut path = out.to_path_buf();
    for component in Path::new(&suffixed).components() {
        match component {
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {}
            component => path.push(component.as_os_str()),
        }
    }
    path
}

// --- goldens -----------------------------------------------------------------

/// One example per surface, relative to `examples/`: the support
/// application's file, or the surface's catalogue example where the support
/// application has none (Rune).
const EXAMPLES: &[(&str, &str)] = &[
    ("mox", "support/support.mox"),
    ("ifml", "support/support.ifml"),
    ("ddd", "support/support.ddd"),
    ("actor", "support/support.actor"),
    ("evt", "support/support.evt"),
    ("deploy", "support/support.deploy"),
    ("uc", "support/support.uc"),
    ("cmmn", "support/support.cmmn"),
    ("dmn", "support/support.dmn"),
    ("intent", "support/support.intent"),
    ("rosetta", "pricing/pricing.rosetta"),
];

fn golden_dir() -> PathBuf {
    workspace_root().join("tests/highlight")
}

fn golden_or_update(path: &Path, generated: &str) -> String {
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::write(path, generated).unwrap_or_else(|error| {
            panic!("write golden {}: {error}", path.display());
        });
        eprintln!("updated {}", path.display());
        return generated.to_string();
    }
    std::fs::read_to_string(path).unwrap_or_else(|error| {
        panic!(
            "read golden {}: {error} — regenerate with PHERO_UPDATE_FIXTURES=1 \
             cargo test -p phero-cli --test cli highlight",
            path.display()
        );
    })
}

fn render_file(input: &Path, format: &str) -> String {
    let out = scratch_dir().join(format!(
        "{}-{}.{format}",
        input
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("input"),
        format
    ));
    let output = run(&[
        input.to_str().expect("utf-8 path"),
        "--format",
        format,
        "--output",
        out.to_str().expect("utf-8 output path"),
    ]);
    assert!(
        output.status.success(),
        "highlight {} failed: {}",
        input.display(),
        stderr(&output)
    );
    std::fs::read_to_string(&out).expect("read highlight output")
}

#[test]
fn json_goldens_for_every_support_example() {
    for (_, file) in EXAMPLES {
        let input = workspace_root().join("examples").join(file);
        let generated = render_file(&input, "json");
        // `support.mox.json`, …, `pricing.rosetta.json`.
        let name = Path::new(file).file_name().unwrap().to_string_lossy();
        let golden = golden_dir().join("json").join(format!("{name}.json"));
        assert_eq!(golden_or_update(&golden, &generated), generated);
    }
}

#[test]
fn html_goldens_for_one_snippet_per_surface() {
    for (surface, _) in EXAMPLES {
        let input = golden_dir()
            .join("snippets")
            .join(format!("{surface}.{surface}"));
        let generated = render_file(&input, "html");
        let golden = golden_dir().join("html").join(format!("{surface}.html"));
        assert_eq!(golden_or_update(&golden, &generated), generated);
    }
}

#[test]
fn a_docs_fence_through_stdin_is_a_golden() {
    let source = "package demo\nclass Book { String title }\n";
    let out = scratch_dir().join("highlight-fence.json");
    let mut child = pherolang()
        .args([
            "highlight",
            "-",
            "--surface",
            "mox",
            "--format",
            "json",
            "--output",
            out.to_str().expect("utf-8 output path"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn highlight");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(source.as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let generated = std::fs::read_to_string(&out).expect("read fence output");
    let golden = golden_dir().join("json/fence.mox.json");
    assert_eq!(golden_or_update(&golden, &generated), generated);
}

#[test]
fn highlighting_is_deterministic() {
    let input = workspace_root().join("examples/support/support.mox");
    let first = render_file(&input, "json");
    let second = render_file(&input, "json");
    assert_eq!(first, second);
}

#[test]
fn json_never_carries_a_machine_path() {
    let input = workspace_root().join("examples/support/support.mox");
    let json = render_file(&input, "json");
    let root = workspace_root().display().to_string();
    assert!(!json.contains(&root), "artifact leaked a machine path");
    assert!(
        !json.contains("\"/home/"),
        "artifact leaked an absolute path"
    );
}

#[test]
fn unknown_surface_and_extension_are_clean_errors() {
    let path = write_source("highlight_unknown.mox", GOOD);
    let unknown = run(&[path.to_str().expect("utf-8 path"), "--surface", "nope"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("unknown surface"));

    let text = write_source("highlight_unknown.txt", GOOD);
    let inferred = run(&[text.to_str().expect("utf-8 path")]);
    assert_eq!(inferred.status.code(), Some(1));
    assert!(stderr(&inferred).contains("cannot infer"));
}

// --- input modes, output shapes and usage errors -----------------------------

fn run_stdin(args: &[&str], source: &[u8]) -> Output {
    let mut child = pherolang()
        .arg("highlight")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn highlight");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(source)
        .expect("write stdin");
    child.wait_with_output().expect("wait")
}

#[test]
fn strict_mode_reports_degradation_and_still_emits_spans() {
    let path = write_source("highlight_strict.mox", "package demo\nclass Book {\n");
    let output = run(&[
        path.to_str().expect("utf-8 path"),
        "--mode",
        "strict",
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("stdout is JSON");
    assert_eq!(json["degraded"], true);
    assert!(!json["spans"].as_array().expect("spans").is_empty());
}

#[test]
fn single_input_output_file_writes_exactly_there() {
    let path = write_source("highlight_out_file.mox", GOOD);
    let out = scratch_dir().join("highlight-one.json");
    let output = run(&[
        path.to_str().expect("utf-8 path"),
        "--output",
        out.to_str().expect("utf-8 output path"),
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).is_empty(),
        "a written artifact is not also printed"
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).expect("read output"))
            .expect("output is JSON");
    assert_eq!(json["surface"], "mox");
}

#[test]
fn single_input_output_directory_mirrors_the_input_path() {
    let path = write_source("highlight_out_dir.mox", GOOD);
    let out = scratch_dir().join("highlight-one-dir");
    std::fs::create_dir_all(&out).expect("create output dir");
    let output = run(&[
        path.to_str().expect("utf-8 path"),
        "--output",
        out.to_str().expect("utf-8 output path"),
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let expected = mirrored_output(&out, &path, "json");
    assert!(expected.is_file(), "missing {}", expected.display());
}

#[test]
fn html_directory_input_writes_one_fragment_per_file() {
    let dir = scratch_dir().join("highlight_html_tree");
    std::fs::create_dir_all(&dir).expect("create tree");
    std::fs::write(dir.join("a.mox"), GOOD).expect("write a");
    std::fs::write(dir.join("b.mox"), GOOD).expect("write b");
    let out = scratch_dir().join("highlight_html_out");
    let output = run(&[
        dir.to_str().expect("utf-8 path"),
        "--format",
        "html",
        "--output",
        out.to_str().expect("utf-8 output path"),
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    for input in [dir.join("a.mox"), dir.join("b.mox")] {
        let expected = mirrored_output(&out, &input, "html");
        let html = std::fs::read_to_string(&expected)
            .unwrap_or_else(|error| panic!("read {}: {error}", expected.display()));
        assert!(html.contains("pherolang-highlight"));
        assert!(html.contains("hl-keyword"));
    }
}

#[test]
fn surface_accepts_an_extension_alias_and_forces_one_file() {
    let path = write_source("highlight_forced.txt", GOOD);
    let output = run(&[
        path.to_str().expect("utf-8 path"),
        "--surface",
        ".mox",
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("stdout is JSON");
    assert_eq!(json["surface"], "mox");

    let alias = run_stdin(
        &["-", "--surface", "domain", "--format", "json"],
        GOOD.as_bytes(),
    );
    assert!(alias.status.success(), "stderr: {}", stderr(&alias));
    let json: serde_json::Value = serde_json::from_str(&stdout(&alias)).expect("stdout is JSON");
    assert_eq!(json["surface"], "mox");
}

#[test]
fn empty_stdin_has_no_spans_and_is_not_degraded() {
    let output = run_stdin(&["-", "--surface", "mox", "--format", "json"], b"");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("stdout is JSON");
    assert_eq!(json["degraded"], false);
    assert_eq!(json["spans"].as_array().expect("spans").len(), 0);
}

#[test]
fn stdin_with_another_input_is_a_usage_error() {
    let path = write_source("highlight_stdin_plus_file.mox", GOOD);
    let output = run(&["-", path.to_str().expect("utf-8 path"), "--surface", "mox"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("stdin"), "{}", stderr(&output));
}

#[test]
fn directory_with_a_forced_surface_is_a_usage_error() {
    let dir = scratch_dir().join("highlight_forced_dir");
    std::fs::create_dir_all(&dir).expect("create dir");
    std::fs::write(dir.join("a.mox"), GOOD).expect("write a");
    let output = run(&[dir.to_str().expect("utf-8 path"), "--surface", "mox"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("directory"), "{}", stderr(&output));
}

#[test]
fn unknown_format_mode_and_option_are_usage_errors() {
    let path = write_source("highlight_usage.mox", GOOD);
    let arg = path.to_str().expect("utf-8 path");

    let format = run(&[arg, "--format", "yaml"]);
    assert_eq!(format.status.code(), Some(2));

    let mode = run(&[arg, "--mode", "sometimes"]);
    assert_eq!(mode.status.code(), Some(2));

    let option = run(&[arg, "--nope"]);
    assert_eq!(option.status.code(), Some(2));
}

#[test]
fn crlf_stdin_hash_covers_the_exact_bytes() {
    let lf = run_stdin(
        &["-", "--surface", "mox", "--format", "json"],
        GOOD.as_bytes(),
    );
    assert!(lf.status.success(), "stderr: {}", stderr(&lf));
    let lf_json: serde_json::Value = serde_json::from_str(&stdout(&lf)).expect("LF JSON");

    let crlf_source = GOOD.replace('\n', "\r\n");
    let crlf = run_stdin(
        &["-", "--surface", "mox", "--format", "json"],
        crlf_source.as_bytes(),
    );
    assert!(crlf.status.success(), "stderr: {}", stderr(&crlf));
    let crlf_json: serde_json::Value = serde_json::from_str(&stdout(&crlf)).expect("CRLF JSON");

    assert!(crlf_json["sourceHash"]
        .as_str()
        .expect("hash")
        .starts_with("sha256:"));
    assert_ne!(
        lf_json["sourceHash"], crlf_json["sourceHash"],
        "the hash covers the exact line-ending bytes"
    );
    for span in crlf_json["spans"].as_array().expect("spans") {
        assert!(span["end"].as_u64().expect("end") <= crlf_source.len() as u64);
    }
}

#[test]
fn help_documents_the_contract() {
    let output = pherolang()
        .args(["highlight", "--help"])
        .output()
        .expect("run highlight --help");
    assert!(output.status.success());
    let help = stdout(&output);
    for flag in ["--format", "--mode", "--surface", "--output"] {
        assert!(help.contains(flag), "help is missing {flag}:\n{help}");
    }
}
