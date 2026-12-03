//! Golden-artifact conformance test: compiling the canonical `.mox` with its
//! `import rune` declaration must produce a [`phero_ir::Model`] whose pretty
//! JSON byte-matches the committed golden artifact, and the artifact must
//! round-trip through `from_json`.
//!
//! Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test
//! rune_import_golden`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use phero_driver::{compile_files, DomainImports, RuneImports, SchemaImports};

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

const MODEL_PATH: &str = "tests/conformance/rune-import/basic.mox";
const RUNE_PATH: &str = "basic.rosetta";
const ARTIFACT_PATH: &str = "tests/conformance/rune-import/basic.mox.json";

const FUNCS_MODEL_PATH: &str = "tests/conformance/rune-import/funcs.mox";
const FUNCS_RUNE_PATH: &str = "funcs.rosetta";
const FUNCS_ARTIFACT_PATH: &str = "tests/conformance/rune-import/funcs.mox.json";

#[test]
fn conformance_rune_model_matches_golden_artifact() {
    golden_artifact_matches(
        MODEL_PATH,
        RUNE_PATH,
        ARTIFACT_PATH,
        &["phero.conformance.sigil", "phero.sigil.fixture"],
    );
}

#[test]
fn conformance_rune_functions_match_golden_artifact() {
    golden_artifact_matches(
        FUNCS_MODEL_PATH,
        FUNCS_RUNE_PATH,
        FUNCS_ARTIFACT_PATH,
        &["phero.conformance.funcs", "phero.sigil.funcs"],
    );
}

/// RN13 (pherolang#404): the pre-0.5 `import sigil` spelling is an alias —
/// the same model written with it lowers to the byte-identical artifact.
#[test]
fn the_import_sigil_alias_lowers_to_the_same_artifact() {
    for (model_path, rune_path, artifact_path, packages) in [
        (
            MODEL_PATH,
            RUNE_PATH,
            ARTIFACT_PATH,
            &["phero.conformance.sigil", "phero.sigil.fixture"][..],
        ),
        (
            FUNCS_MODEL_PATH,
            FUNCS_RUNE_PATH,
            FUNCS_ARTIFACT_PATH,
            &["phero.conformance.funcs", "phero.sigil.funcs"][..],
        ),
    ] {
        let source = read_model(model_path);
        let alias = source.replace("import rune ", "import sigil ");
        assert_ne!(alias, source, "{model_path} must use `import rune`");
        let json = compile_to_json(model_path, alias, rune_path, packages);
        let expected =
            std::fs::read_to_string(fixture_path(artifact_path)).expect("read golden artifact");
        assert_eq!(json, expected, "the alias must not change {artifact_path}");
    }
}

fn read_model(model_path: &str) -> String {
    std::fs::read_to_string(fixture_path(model_path))
        .unwrap_or_else(|error| panic!("read conformance model {model_path}: {error}"))
}

/// Compiles the canonical `.mox` with its `import rune` declaration and
/// byte-compares the resulting IR artifact against the committed golden.
fn golden_artifact_matches(
    model_path: &str,
    rune_path: &str,
    artifact_path: &str,
    expected_packages: &[&str],
) {
    let json = compile_to_json(
        model_path,
        read_model(model_path),
        rune_path,
        expected_packages,
    );
    let artifact = fixture_path(artifact_path);
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::create_dir_all(artifact.parent().unwrap()).unwrap();
        std::fs::write(&artifact, &json).unwrap();
        eprintln!("updated {}", artifact.display());
        return;
    }
    let expected = std::fs::read_to_string(&artifact).unwrap_or_else(|_| {
        panic!("missing golden artifact {artifact_path}; regenerate with PHERO_UPDATE_FIXTURES=1")
    });
    assert_eq!(
        json, expected,
        "IR artifact for {model_path} drifted from the golden file"
    );
}

/// Compiles `source` (the model at `model_path`) with its rosetta import
/// provided, asserts a clean compile and the package emission, and returns
/// the pretty IR JSON.
fn compile_to_json(
    model_path: &str,
    source: String,
    rune_path: &str,
    expected_packages: &[&str],
) -> String {
    let model_absolute = fixture_path(model_path);
    let rune_absolute = model_absolute
        .parent()
        .expect("model directory")
        .join(rune_path);
    let rosetta = std::fs::read_to_string(&rune_absolute)
        .unwrap_or_else(|error| panic!("read conformance rosetta {rune_path}: {error}"));

    // The driver is filesystem-free: the harness resolves the rune import
    // the way the CLI does (relative to the model file) and provides the
    // rosetta text under the model's absolute path.
    let rune = RuneImports::new().provide(
        model_absolute.to_str().expect("utf-8 path"),
        rune_path,
        rosetta,
    );
    let compilation = compile_files(
        &[(
            model_absolute.to_str().expect("utf-8 path").to_string(),
            source,
        )],
        &DomainImports {
            schemas: SchemaImports::new(),
            rune,
            vocab: Default::default(),
        },
    );
    let mut diagnostics = compilation.diagnostics.clone();
    diagnostics.extend(compilation.rune_diagnostics.clone());
    assert!(
        diagnostics.is_empty(),
        "conformance model must compile clean: {:?}",
        diagnostics
    );
    let model = compilation.model.expect("model lowered");
    assert_eq!(model.format_version, phero_ir::FORMAT_VERSION);
    // The declared package first, then the synthetic namespace package; the
    // builtin `com.rosetta.model` is absent (only primitives referenced).
    assert_eq!(
        model
            .packages
            .iter()
            .map(|package| package.name.as_str())
            .collect::<Vec<_>>(),
        expected_packages,
        "package emission for {model_path}"
    );

    model.to_json_pretty().expect("serialize IR")
}

#[test]
fn golden_artifact_round_trips_through_from_json() {
    for artifact_path in [ARTIFACT_PATH, FUNCS_ARTIFACT_PATH] {
        let expected = std::fs::read_to_string(fixture_path(artifact_path))
            .unwrap_or_else(|error| panic!("read golden artifact {artifact_path}: {error}"));
        let model =
            phero_ir::Model::from_json(&expected).expect("golden artifact must deserialize");
        assert_eq!(model.format_version, phero_ir::FORMAT_VERSION);
        let reserialized = model.to_json_pretty().expect("re-serialize IR");
        assert_eq!(reserialized, expected, "artifact round trip must be stable");
    }
}
