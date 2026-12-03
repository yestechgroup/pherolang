//! The Studio's guided "break it" scenarios (ADR 0015, ST5), pinned by the
//! real CLI: `site/data/studio/scenarios.json` names edits to the
//! `examples/support` sources, and each one's `expect` — every file that
//! fails, with the diagnostic codes attributed to it — is what `pherolang
//! check` reports in project mode over a scratch copy of the example with
//! those edits applied. The Studio sidebar applies the same edits in the
//! browser, so a scenario the compiler stops reporting fails here first.
//!
//! An edit's `find` must occur exactly once in the text it applies to: it
//! is the edit's range, located in the current sources instead of pinned
//! line numbers. Every diagnostic a scenario produces must carry a code, so
//! the narration can point at `pherolang explain`.
//!
//! The edits and narration are authored; `expect` is generated. Regenerate
//! with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-cli --test cli studio`
//! and read the diff.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::support::{pherolang, scratch_dir, workspace_root};

const SCENARIOS: &str = "site/data/studio/scenarios.json";

/// Per file: the sorted, de-duplicated codes attributed to it.
type Observed = BTreeMap<String, BTreeSet<String>>;

fn scenarios() -> Value {
    let text = std::fs::read_to_string(workspace_root().join(SCENARIOS)).expect("read scenarios");
    serde_json::from_str(&text).expect("scenarios.json parses")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create copy dir");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

/// A fresh copy of the example at `<scratch>/<name>/examples/support`, with
/// the pattern library `support.ifml` imports at its relative path.
fn example_copy(name: &str) -> PathBuf {
    let root = scratch_dir().join(name);
    let _ = std::fs::remove_dir_all(&root);
    let repo = workspace_root();
    let example = root.join("examples/support");
    copy_dir(&repo.join("examples/support"), &example);
    copy_dir(&repo.join("patterns/ifml"), &root.join("patterns/ifml"));
    example
}

/// The surface files directly under the example (the ones `check` reports).
fn surface_files(example: &Path) -> BTreeSet<String> {
    std::fs::read_dir(example)
        .expect("read example")
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            (entry.file_type().ok()?.is_file() && name.contains('.')).then_some(name)
        })
        .collect()
}

fn leading_code(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    let mut chars = token.chars();
    let prefix = chars.next()?;
    let digits: String = chars.collect();
    (matches!(prefix, 'E' | 'W' | 'X')
        && digits.len() == 4
        && digits.chars().all(|c| c.is_ascii_digit()))
    .then(|| token.to_string())
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Runs `pherolang check` over `example` and attributes every diagnostic to
/// a file: a rendered header (`Error: E0360 …`) belongs to the file its
/// `╭─[ path:line:col ]` line names, and a nested `  path: E0622 …` line
/// (a dependency that did not compile) to the file it names. A file that
/// does not print `OK` fails even with no code of its own (it stopped at
/// an import). Uncoded diagnostics are returned separately.
fn check(example: &Path) -> (Observed, Vec<String>, String) {
    let output = pherolang()
        .arg("check")
        .arg(example)
        .output()
        .expect("run pherolang check");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let files = surface_files(example);
    let ok: BTreeSet<String> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("OK "))
        .map(|path| base_name(path).to_string())
        .collect();

    let mut observed = Observed::new();
    for file in files.iter().filter(|file| !ok.contains(*file)) {
        observed.entry(file.clone()).or_default();
    }
    let mut uncoded = Vec::new();
    let mut header: Option<(Option<String>, String)> = None;
    for line in stderr.lines() {
        if let Some(rest) = line
            .strip_prefix("Error: ")
            .or_else(|| line.strip_prefix("Warning: "))
        {
            header = Some((leading_code(rest), rest.to_string()));
            continue;
        }
        if let Some(start) = line.find("╭─[ ") {
            if let Some((code, message)) = header.take() {
                let location = &line[start + "╭─[ ".len()..];
                let path = location.split(':').next().unwrap_or_default();
                let file = base_name(path).to_string();
                match code {
                    Some(code) => {
                        observed.entry(file).or_default().insert(code);
                    }
                    None => uncoded.push(format!("{file}: {message}")),
                }
            }
            continue;
        }
        if let Some(nested) = line.strip_prefix("  ") {
            if let Some((path, message)) = nested.split_once(": ") {
                let file = base_name(path);
                if files.contains(file) {
                    match leading_code(message) {
                        Some(code) => {
                            observed.entry(file.to_string()).or_default().insert(code);
                        }
                        None => uncoded.push(format!("{file}: {message}")),
                    }
                }
            }
        }
    }
    uncoded.sort();
    uncoded.dedup();
    (observed, uncoded, stderr)
}

/// Applies `edits` to `text` in order; each `find` must occur exactly once.
fn apply(id: &str, mut text: String, edits: &[Value]) -> String {
    for edit in edits {
        let find = edit["find"].as_str().expect("edit.find");
        let replace = edit["replace"].as_str().expect("edit.replace");
        let count = text.matches(find).count();
        assert_eq!(
            count, 1,
            "scenario '{id}': `find` must occur exactly once in the text it edits, found {count}: {find:?}"
        );
        text = text.replacen(find, replace, 1);
    }
    text
}

fn expect_of(scenario: &Value) -> Observed {
    scenario["expect"]
        .as_object()
        .expect("scenario.expect is an object")
        .iter()
        .map(|(file, codes)| {
            let codes = codes
                .as_array()
                .expect("expect values are arrays")
                .iter()
                .map(|code| code.as_str().expect("codes are strings").to_string())
                .collect();
            (file.clone(), codes)
        })
        .collect()
}

/// `expect` on one line, the way the file keeps it.
fn render_expect(observed: &Observed) -> String {
    let entries: Vec<String> = observed
        .iter()
        .map(|(file, codes)| {
            let codes: Vec<String> = codes.iter().map(|code| format!("\"{code}\"")).collect();
            format!("\"{file}\": [{}]", codes.join(", "))
        })
        .collect();
    if entries.is_empty() {
        "{}".to_string()
    } else {
        format!("{{ {} }}", entries.join(", "))
    }
}

#[test]
fn studio_scenarios_are_well_formed() {
    let data = scenarios();
    assert_eq!(data["formatVersion"], 1);
    assert_eq!(data["example"], "examples/support");
    let files = surface_files(&workspace_root().join("examples/support"));
    let mut ids = BTreeSet::new();
    let list = data["scenarios"].as_array().expect("scenarios array");
    assert!(!list.is_empty(), "at least one scenario");
    for scenario in list {
        let id = scenario["id"].as_str().expect("scenario.id");
        assert!(ids.insert(id), "duplicate scenario id '{id}'");
        assert!(
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "scenario id '{id}' is a lowercase slug"
        );
        let file = scenario["file"].as_str().expect("scenario.file");
        assert!(
            files.contains(file),
            "scenario '{id}' edits unknown file '{file}'"
        );
        let title = scenario["title"].as_str().expect("scenario.title");
        assert!(
            !title.is_empty() && !title.ends_with('.'),
            "scenario '{id}': a title, not a sentence"
        );
        let narration = scenario["narration"].as_str().expect("scenario.narration");
        assert!(
            narration.ends_with('.'),
            "scenario '{id}': the narration is one sentence"
        );
        assert!(
            !scenario["edits"]
                .as_array()
                .expect("scenario.edits")
                .is_empty(),
            "scenario '{id}' has edits"
        );
        assert!(
            !expect_of(scenario).is_empty(),
            "scenario '{id}' must break something"
        );
    }
}

#[test]
fn studio_baseline_checks_clean() {
    let example = example_copy("baseline");
    let (observed, uncoded, stderr) = check(&example);
    assert!(
        observed.is_empty() && uncoded.is_empty(),
        "the unedited example must check clean: {observed:?}\n{stderr}"
    );
}

#[test]
fn studio_scenarios_report_their_pinned_codes() {
    let data = scenarios();
    let update = std::env::var_os("PHERO_UPDATE_FIXTURES").is_some();
    let mut rendered = Vec::new();
    let mut failures = Vec::new();
    for scenario in data["scenarios"].as_array().expect("scenarios array") {
        let id = scenario["id"].as_str().expect("scenario.id");
        let file = scenario["file"].as_str().expect("scenario.file");
        let example = example_copy(id);
        let path = example.join(file);
        let text = std::fs::read_to_string(&path).expect("read edited file");
        let edits = scenario["edits"].as_array().expect("scenario.edits");
        std::fs::write(&path, apply(id, text, edits)).expect("write edited file");

        let (observed, uncoded, stderr) = check(&example);
        assert!(
            uncoded.is_empty(),
            "scenario '{id}': every diagnostic must carry a code, these do not: {uncoded:#?}\n{stderr}"
        );
        rendered.push(render_expect(&observed));
        let expected = expect_of(scenario);
        if observed != expected {
            failures.push(format!(
                "scenario '{id}':\n  expected {}\n  observed {}",
                render_expect(&expected),
                render_expect(&observed)
            ));
        }
    }
    if update {
        let path = workspace_root().join(SCENARIOS);
        let text = std::fs::read_to_string(&path).expect("read scenarios");
        let mut out = String::new();
        let mut rest = text.as_str();
        for expect in &rendered {
            let at = rest
                .find("\"expect\": ")
                .expect("one `expect` line per scenario");
            let line_end = rest[at..].find('\n').map_or(rest.len(), |end| at + end);
            let comma = if rest[at..line_end].trim_end().ends_with(',') {
                ","
            } else {
                ""
            };
            out.push_str(&rest[..at]);
            out.push_str(&format!("\"expect\": {expect}{comma}"));
            rest = &rest[line_end..];
        }
        out.push_str(rest);
        std::fs::write(&path, out).expect("write scenarios");
        return;
    }
    assert!(
        failures.is_empty(),
        "{}\nregenerate with PHERO_UPDATE_FIXTURES=1 cargo test -p phero-cli --test cli studio, then read the diff",
        failures.join("\n")
    );
}
