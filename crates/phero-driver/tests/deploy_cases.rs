//! Deploy awareness of owned cases (CM5, issue pherolang#429): a component
//! whose bound design module **owns cases** requires `durableState` +
//! `timers`; standalone/dockerCompose/kubernetes provide them, and
//! `cloudflareWorkers` only through a `<kind> -> cloudflare.durableObjects`
//! mapping. The case store (`caseStore`) defaults to the engine of the
//! database the component connects to, lands in the effective settings
//! (so policies see it), and must be hostable on the target.
//!
//! The positive fixture is `tests/conformance/deploy/cased.deploy` (golden
//! `cased.deploy.json`), compiled through the same gatherer the CLI uses —
//! the imported design carries its owned case. Regenerate with
//! `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test deploy_cases`.

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .canonicalize()
        .expect("workspace root")
}

const DEPLOY: &str = "tests/conformance/deploy/cased.deploy";
const ARTIFACT: &str = "tests/conformance/deploy/cased.deploy.json";

/// Compiles `source` as if it were the cased fixture: imports gather from
/// disk relative to the fixture (the CLI's closure, owned cases included).
fn compile(source: &str) -> phero_driver::DeployCompilation {
    let path = workspace_root().join(DEPLOY).display().to_string();
    let pairs = phero_driver::project::gather_deploy_imports(
        &path,
        source,
        |text| phero_driver::project::import_paths(phero_driver::SurfaceKind::Deploy, text),
        &mut |resolved| std::fs::read_to_string(resolved).ok(),
    )
    .expect("the deploy closure gathers");
    phero_driver::compile_deploy_str(&path, source, &phero_driver::CompileInputs::from(pairs))
}

fn fixture() -> String {
    std::fs::read_to_string(workspace_root().join(DEPLOY)).expect("cased.deploy")
}

fn errors(compilation: &phero_driver::DeployCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.is_error())
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

#[test]
fn a_cased_deployment_compiles_on_the_cluster_and_the_mapped_edge() {
    let compilation = compile(&fixture());
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        compilation.diagnostics
    );
    let json = compilation
        .model
        .expect("deployment artifact")
        .to_json_pretty()
        .expect("serialize");
    let golden = workspace_root().join(ARTIFACT);
    if std::env::var_os("PHERO_UPDATE_FIXTURES").is_some() {
        std::fs::write(&golden, &json).expect("write golden");
    }
    assert_eq!(
        json,
        std::fs::read_to_string(&golden).expect("golden"),
        "cased.deploy golden drifted"
    );
}

#[test]
fn the_edge_without_a_durable_objects_mapping_rejects_the_case_host_by_name() {
    let source = fixture().replace("        api -> cloudflare.durableObjects\n", "");
    let compilation = compile(&source);
    assert!(compilation.model.is_none());
    let errors = errors(&compilation);
    for capability in ["durableState", "timers"] {
        let expected = format!(
            "component 'api' requires capability '{capability}', which target \
             'cloudflareWorkers' does not provide"
        );
        assert!(errors.contains(&expected), "{errors:?}");
    }
    let help = compilation
        .diagnostics
        .iter()
        .find_map(|(_, diagnostic)| diagnostic.help.clone())
        .expect("help");
    assert!(
        help.contains("`api -> cloudflare.durableObjects` mapping"),
        "{help}"
    );
}

#[test]
fn the_case_store_defaults_to_the_connected_database_and_policies_see_it() {
    // The cluster's default is postgres (through `connects api -> db`), so
    // a policy pinning another store fails.
    let source = fixture().replace(
        "require (api.caseStore == \"postgres\")",
        "require (api.caseStore == \"sqlite\")",
    );
    let errors = errors(&compile(&source));
    assert!(
        errors
            .iter()
            .any(|message| message.contains("api.caseStore == \"sqlite\"")),
        "{errors:?}"
    );
}

#[test]
fn a_case_store_the_target_cannot_host_is_an_error() {
    let source = fixture().replace(
        "        api.runtime: worker\n",
        "        api.runtime: worker\n        api.caseStore: postgres\n",
    );
    let errors = errors(&compile(&source));
    assert!(
        errors.contains(
            &"component 'api' case store 'postgres' is not available on target \
              'cloudflareWorkers'"
                .to_string()
        ),
        "{errors:?}"
    );
}

#[test]
fn durable_objects_as_the_store_needs_the_mapping() {
    let source = fixture().replace(
        "        api.runtime: container\n",
        "        api.runtime: container\n        api.caseStore: durableObjects\n",
    );
    let errors = errors(&compile(&source));
    assert!(
        errors.iter().any(|message| message.starts_with(
            "component 'api' case store 'durableObjects' needs a `api -> cloudflare.durableObjects` mapping"
        )),
        "{errors:?}"
    );
}

#[test]
fn a_case_host_with_no_store_is_an_error() {
    let source = fixture()
        .replace("    connects api -> db\n", "")
        .replace("    require (api.caseStore == \"postgres\")\n", "");
    let errors = errors(&compile(&source));
    assert!(
        errors.contains(
            &"component 'api' hosts cases but has no case store on target 'kubernetes'"
                .to_string()
        ),
        "{errors:?}"
    );
}
