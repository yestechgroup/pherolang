//! Offline goldens for the Rune oracle fixtures (RN5, pherolang#396).
//!
//! `tests/rune/oracle/` holds the fixtures the Java `com.regnosys.rosetta`
//! oracle checks (`scripts/rune/oracle_compare.py`). Each single file, and
//! each `<group>.multi/` directory as one workspace, compiles here exactly as
//! `pherolang ir --exact` compiles it (`compile_rune` with
//! `RuneSelection::Exact`). The resulting `sigil-model/1` JSON is
//! byte-compared against a committed golden: `<name>.expected.json` beside a
//! single file, `expected.json` inside a group.
//!
//! A parser or resolver change that moves the model therefore fails here,
//! offline and without Java. That the committed goldens *are* the oracle's
//! answer is the deep gate's job: `scripts/ci-local.sh rune-oracle`
//! (`oracle_compare.py --goldens`) normalises each golden and the fresh Java
//! dump and compares them (`docs/GOLDENS.md`, "The Rune deep gate").
//!
//! Pool keys are fixture-relative (`model-basic.rosetta`,
//! `builtins.multi/dep.rosetta`), so the goldens do not depend on the
//! checkout's location. Regenerate with `PHERO_UPDATE_FIXTURES=1`, then read
//! the diff.

use std::path::{Path, PathBuf};

use phero_driver::rune::{compile_rune, RuneSelection};

fn oracle_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/rune/oracle")
        .canonicalize()
        .expect("tests/rune/oracle must exist")
}

/// One oracle case: the files compiled together and the golden they pin.
struct Case {
    /// Fixture-relative pool keys, sorted.
    files: Vec<String>,
    golden: PathBuf,
}

/// Every single-file fixture and every `.multi/` group, in path order.
fn cases(root: &Path) -> Vec<Case> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(root)
        .expect("read tests/rune/oracle")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    let mut out = Vec::new();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() && name.ends_with(".multi") {
            let mut files: Vec<String> = std::fs::read_dir(&path)
                .expect("read a .multi group")
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|file| file.extension().is_some_and(|ext| ext == "rosetta"))
                .map(|file| format!("{name}/{}", file.file_name().unwrap().to_string_lossy()))
                .collect();
            files.sort();
            if !files.is_empty() {
                out.push(Case {
                    files,
                    golden: path.join("expected.json"),
                });
            }
        } else if let Some(stem) = name.strip_suffix(".rosetta") {
            out.push(Case {
                files: vec![name.clone()],
                golden: root.join(format!("{stem}.expected.json")),
            });
        }
    }
    out
}

/// The golden bytes for one case: the pretty model JSON with sorted keys and
/// one trailing newline (`docs/GOLDENS.md`).
fn render(root: &Path, case: &Case) -> Result<String, String> {
    let pool: Vec<(String, String)> = case
        .files
        .iter()
        .map(|key| {
            std::fs::read_to_string(root.join(key))
                .map(|text| (key.clone(), text))
                .map_err(|error| format!("read {key}: {error}"))
        })
        .collect::<Result<_, _>>()?;
    let compilation = compile_rune(&[], &pool, RuneSelection::Exact);
    let model = compilation
        .model
        .ok_or_else(|| format!("no model: {:?}", compilation.diagnostics))?;
    Ok(
        serde_json::to_string_pretty(&phero_backend_common::canonical_key_order(model))
            .expect("serialize")
            + "\n",
    )
}

fn updating() -> bool {
    std::env::var("PHERO_UPDATE_FIXTURES").is_ok_and(|value| value == "1")
}

#[test]
fn oracle_fixtures_match_their_goldens() {
    let root = oracle_root();
    let cases = cases(&root);
    assert!(
        cases.iter().any(|case| case.files.len() > 1),
        "the .multi groups are part of the corpus"
    );
    let mut failures = Vec::new();
    for case in &cases {
        let label = case.files.join(" + ");
        let actual = match render(&root, case) {
            Ok(actual) => actual,
            Err(error) => {
                failures.push(format!("{label}: {error}"));
                continue;
            }
        };
        if updating() {
            std::fs::write(&case.golden, &actual).expect("write golden");
            println!("updated {}", case.golden.display());
            continue;
        }
        match std::fs::read_to_string(&case.golden) {
            Ok(expected) if expected == actual => {}
            Ok(_) => failures.push(format!(
                "{label}: the model moved from {} (regenerate with PHERO_UPDATE_FIXTURES=1, then run scripts/ci-local.sh rune-oracle)",
                case.golden.display()
            )),
            Err(_) => failures.push(format!(
                "{label}: missing golden {} (regenerate with PHERO_UPDATE_FIXTURES=1)",
                case.golden.display()
            )),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} oracle cases failed:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn rendering_is_deterministic() {
    let root = oracle_root();
    for case in cases(&root) {
        assert_eq!(render(&root, &case), render(&root, &case));
    }
}
