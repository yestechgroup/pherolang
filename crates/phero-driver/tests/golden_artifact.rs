//! Golden-artifact conformance test: the driver output for each flagship
//! model must byte-match the committed Core IR artifact.
//!
//! Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use phero_driver::compile_str;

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

/// Every conformance model and its committed golden artifact.
const MODELS: &[(&str, &str)] = &[
    (
        "tests/conformance/models/library.mox",
        "tests/conformance/artifacts/library.phero.json",
    ),
    (
        "tests/conformance/models/currency.mox",
        "tests/conformance/artifacts/currency.phero.json",
    ),
    (
        "tests/conformance/models/actors.mox",
        "tests/conformance/artifacts/actors.phero.json",
    ),
    (
        "tests/conformance/models/actors.actor",
        "tests/conformance/artifacts/actors.actors.phero.json",
    ),
    (
        "tests/conformance/models/packagedoc.mox",
        "tests/conformance/artifacts/packagedoc.phero.json",
    ),
    (
        "tests/conformance/models/import_schema.mox",
        "tests/conformance/artifacts/import_schema.phero.json",
    ),
    (
        "tests/conformance/models/name_uniqueness.mox",
        "tests/conformance/artifacts/name_uniqueness.phero.json",
    ),
    (
        "tests/conformance/models/register.mox",
        "tests/conformance/artifacts/register.phero.json",
    ),
    (
        "tests/conformance/models/collections.mox",
        "tests/conformance/artifacts/collections.phero.json",
    ),
];

/// The one conformance model with `import schema` declarations. The driver
/// is filesystem-free, so its harness resolves each import path relative to
/// the model directory (exactly like the CLI does), reads the sibling JSON
/// fixture, and passes the content through the `DomainImports` bundle on
/// `compile_str`.
/// Every other model keeps compiling with plain `compile_str`.
fn compile_conformance_model(relative_path: &str) -> phero_ir::Model {
    // Absolute path: the driver reads `vocab/` and `model.lock` relative to
    // the model path, and tests run with the crate dir as CWD.
    let absolute = fixture_path(relative_path);
    let source = std::fs::read_to_string(&absolute)
        .unwrap_or_else(|error| panic!("read conformance model {relative_path}: {error}"));
    let path = absolute.to_str().expect("utf-8 path");
    let parsed = phero_syntax::parse(&source);
    let imports = parsed
        .ast
        .as_ref()
        .map(|ast| {
            ast.declarations.iter().filter_map(|decl| match decl {
                phero_syntax::ast::Decl::ImportSchema(import) => Some(import),
                _ => None,
            })
        })
        .map(|imports| imports.collect::<Vec<_>>())
        .unwrap_or_default();
    if imports.is_empty() {
        let compilation = compile_str(path, &source, &phero_driver::DomainImports::default());
        assert!(
            compilation.diagnostics.is_empty(),
            "conformance model {relative_path} must compile cleanly: {:?}",
            compilation.diagnostics
        );
        return compilation.model.expect("model lowered");
    }
    let dir = absolute.parent().expect("model has a parent");
    let mut schema_imports = phero_driver::SchemaImports::new();
    for import in imports {
        let resolved = dir.join(&import.path);
        let json = std::fs::read_to_string(&resolved)
            .unwrap_or_else(|error| panic!("read imported schema {}: {error}", resolved.display()));
        schema_imports = schema_imports.provide(path, import.path.clone(), json);
    }
    let compilation = phero_driver::compile_str(
        path,
        &source,
        &phero_driver::DomainImports {
            schemas: schema_imports,
            rune: phero_driver::RuneImports::new(),
            vocab: Default::default(),
        },
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "conformance model {relative_path} must compile cleanly: {:?}",
        compilation.diagnostics
    );
    compilation.model.expect("model lowered")
}

/// Compiles a conformance `.actor` file against the domain models it
/// imports. Import paths resolve relative to the actor file's directory;
/// each imported file's path string is passed exactly as imported.
fn compile_conformance_actor_file(relative_path: &str) -> phero_ir::ActorModel {
    let absolute = fixture_path(relative_path);
    let source = std::fs::read_to_string(&absolute)
        .unwrap_or_else(|error| panic!("read conformance actor file {relative_path}: {error}"));
    let dir = absolute.parent().expect("actor file has a parent");
    let parsed = phero_syntax::parse_actors(&source);
    let domains: Vec<(String, String)> = parsed
        .ast
        .expect("conformance actor file parses")
        .imports
        .iter()
        .map(|import| {
            let resolved = dir.join(&import.path);
            let text = std::fs::read_to_string(&resolved).unwrap_or_else(|error| {
                panic!("read imported domain {}: {error}", resolved.display())
            });
            (import.path.clone(), text)
        })
        .collect();
    let compilation = phero_driver::compile_actors_str(
        absolute.to_str().expect("utf-8 path"),
        &source,
        &phero_driver::CompileInputs::from_domains(&domains),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "conformance actor file {relative_path} must compile cleanly: {:?}",
        compilation.diagnostics
    );
    compilation.model.expect("actor model lowered")
}

#[test]
fn conformance_models_match_golden_artifacts() {
    for (model_path, artifact_path) in MODELS {
        let json = if model_path.ends_with(".actor") {
            compile_conformance_actor_file(model_path)
                .to_json_pretty()
                .expect("serialize actor IR")
        } else {
            compile_conformance_model(model_path)
                .to_json_pretty()
                .expect("serialize IR")
        };

        let artifact = fixture_path(artifact_path);
        if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
            std::fs::create_dir_all(artifact.parent().unwrap()).unwrap();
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
            "IR artifact for {model_path} drifted from the golden file"
        );
    }
}

/// The `model.lock` committed next to the conformance models must pin the
/// exact bytes of the vendored snapshot (hermetic builds key on this).
#[test]
fn currency_lockfile_digest_matches_vendored_snapshot() {
    let snapshot = std::fs::read(fixture_path(
        "tests/conformance/models/vocab/iso-4217@2024-01-01.json",
    ))
    .expect("read vendored snapshot");
    let lockfile =
        phero_vocab::Lockfile::read(&fixture_path("tests/conformance/models/model.lock"))
            .expect("read model.lock");
    let entry = lockfile
        .entry_for("iso:4217")
        .expect("model.lock pins iso:4217");
    assert_eq!(entry.version, "2024-01-01");
    assert_eq!(
        entry.digest,
        phero_vocab::digest(&snapshot),
        "lockfile digest must match the committed snapshot bytes"
    );
}

/// The name-uniqueness conformance model pins the override's IR flow: the
/// contained value object (the exemption shape) keeps deriving —
/// `table_name` stays `None` — while the `table "…"` override rides
/// verbatim (issue pherolang#177).
#[test]
fn name_uniqueness_model_carries_the_table_override() {
    let model = compile_conformance_model("tests/conformance/models/name_uniqueness.mox");
    let package = &model.packages[0];
    assert_eq!(package.name, "nz.example.payroll");

    let by_name = |name: &str| -> &phero_ir::ClassDef {
        package
            .classes
            .iter()
            .find(|class| class.name == name)
            .unwrap_or_else(|| panic!("class '{name}' lowered"))
    };
    assert_eq!(by_name("PayRunType").table_name, None);
    assert_eq!(
        by_name("StatusLabel").table_name.as_deref(),
        Some("pay_run_status_label")
    );
}

/// The currency conformance model lowers its vocabulary with the vendored
/// entries embedded (entries are EMBEDDED so artifacts stay self-contained).
#[test]
fn currency_model_lowers_embedded_vocabulary_entries() {
    let model = compile_conformance_model("tests/conformance/models/currency.mox");
    let package = &model.packages[0];
    assert_eq!(package.name, "nz.example.payments");

    let vocabulary = &package.vocabularies[0];
    assert_eq!(vocabulary.name, "Currency");
    assert_eq!(vocabulary.source, "iso:4217");
    assert_eq!(vocabulary.version.as_deref(), Some("2024-01-01"));
    assert_eq!(vocabulary.key, "alpha3");
    assert_eq!(vocabulary.entries.len(), 5);
    assert_eq!(vocabulary.entries[0].key, "USD");
    assert_eq!(
        vocabulary.entries[0].facets["symbol"],
        phero_ir::DefaultValue::String("$".to_string())
    );
    assert_eq!(
        vocabulary.entries[2].facets["minorUnits"],
        phero_ir::DefaultValue::Int(0)
    );
    let account = &package.classes[0];
    assert_eq!(account.name, "Account");
    assert_eq!(
        account.features[1].type_,
        phero_ir::TypeRef::Vocabulary {
            package: "nz.example.payments".to_string(),
            name: "Currency".to_string(),
        }
    );
}

/// The register conformance model pins the marker flow (issue pherolang#181):
/// register classes lower with `kind: register` — their attributes as
/// ordinary attribute features with stable declaration-order ids — while
/// the ordinary classes of the same model stay entity classes.
#[test]
fn register_model_lowers_the_class_kind_marker() {
    let model = compile_conformance_model("tests/conformance/models/register.mox");
    let package = &model.packages[0];
    assert_eq!(package.name, "nz.example.org");

    let by_name = |name: &str| -> &phero_ir::ClassDef {
        package
            .classes
            .iter()
            .find(|class| class.name == name)
            .unwrap_or_else(|| panic!("class '{name}' lowered"))
    };
    assert_eq!(by_name("Role").kind, phero_ir::ClassKind::Register);
    assert_eq!(by_name("Team").kind, phero_ir::ClassKind::Register);
    assert_eq!(by_name("CostCenter").kind, phero_ir::ClassKind::Entity);
    assert_eq!(by_name("Person").kind, phero_ir::ClassKind::Entity);

    // Feature ids assign like any class's: declaration order, 0-based.
    let ids: Vec<u32> = by_name("Role").features.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![0, 1, 2]);
    // `refers Role` in the ordinary class resolves onto the register class.
    assert_eq!(
        by_name("Person").features[1].type_,
        phero_ir::TypeRef::Class {
            package: "nz.example.org".to_string(),
            name: "Role".to_string(),
        }
    );
}
