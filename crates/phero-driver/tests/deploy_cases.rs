//! Deploy awareness of owned cases (CM5, issue pherolang#429): a component
//! whose bound design module **owns cases** requires `durableState` +
//! `timers`; standalone/dockerCompose/kubernetes provide them, and
//! `cloudflareWorkers` only through a `<kind> -> cloudflare.durableObjects`
//! or `<kind> -> cloudflare.workflows` mapping (pherolang#478). The case store (`caseStore`) defaults to the engine of the
//! database the component connects to, lands in the effective settings
//! (so policies see it), and must be hostable on the target — on
//! `cloudflareWorkers` that is `d1`, or an external `postgres` reached through
//! a `database -> cloudflare.hyperdrive` mapping (pherolang#479).
//!
//! The positive fixture is `tests/conformance/deploy/cased.deploy` (golden
//! `cased.deploy.json`; the Workflows/Hyperdrive edge is
//! `cased_cloudflare.deploy`, golden `cased_cloudflare.deploy.json`), compiled through the same gatherer the CLI uses —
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
const CLOUDFLARE: &str = "tests/conformance/deploy/cased_cloudflare.deploy";
const CLOUDFLARE_ARTIFACT: &str = "tests/conformance/deploy/cased_cloudflare.deploy.json";

/// Compiles `source` as if it were the cased fixture: imports gather from
/// disk relative to the fixture (the CLI's closure, owned cases included).
fn compile(source: &str) -> phero_driver::DeployCompilation {
    compile_at(DEPLOY, source)
}

fn compile_at(fixture: &str, source: &str) -> phero_driver::DeployCompilation {
    let path = workspace_root().join(fixture).display().to_string();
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

fn cloudflare_fixture() -> String {
    std::fs::read_to_string(workspace_root().join(CLOUDFLARE)).expect("cased_cloudflare.deploy")
}

fn helps(compilation: &phero_driver::DeployCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .filter_map(|(_, diagnostic)| diagnostic.help.clone())
        .collect()
}

/// Asserts `compilation` is clean and its artifact matches `golden`.
fn assert_golden(compilation: phero_driver::DeployCompilation, golden: &str) {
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
    let golden = workspace_root().join(golden);
    if std::env::var_os("PHERO_UPDATE_FIXTURES").is_some() {
        std::fs::write(&golden, &json).expect("write golden");
    }
    assert_eq!(
        json,
        std::fs::read_to_string(&golden).expect("golden"),
        "{} drifted",
        golden.display()
    );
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
    assert_golden(compile(&fixture()), ARTIFACT);
}

#[test]
fn a_workflows_mapping_alone_hosts_cases_and_hyperdrive_admits_postgres() {
    // pherolang#478 + #479: no Durable Objects anywhere; the D1 projection and
    // the Hyperdrive-reached Postgres projection both compile.
    assert_golden(
        compile_at(CLOUDFLARE, &cloudflare_fixture()),
        CLOUDFLARE_ARTIFACT,
    );
}

#[test]
fn the_edge_with_neither_case_hosting_mapping_names_both() {
    let source = cloudflare_fixture().replace("        api -> cloudflare.workflows\n", "");
    let compilation = compile_at(CLOUDFLARE, &source);
    assert!(compilation.model.is_none());
    let errors = errors(&compilation);
    for capability in ["durableState", "timers"] {
        let expected = format!(
            "E0713 component 'api' requires capability '{capability}', which target \
             'cloudflareWorkers' does not provide"
        );
        assert!(errors.contains(&expected), "{errors:?}");
    }
    assert!(
        helps(&compilation).iter().any(|help| help.contains(
            "`api -> cloudflare.durableObjects` or `api -> cloudflare.workflows` mapping"
        )),
        "{:?}",
        helps(&compilation)
    );
}

#[test]
fn a_workflows_mapping_does_not_make_durable_objects_a_store() {
    let source = cloudflare_fixture().replace(
        "        db.engine: d1\n",
        "        db.engine: d1\n        api.caseStore: durableObjects\n",
    );
    let errors = errors(&compile_at(CLOUDFLARE, &source));
    assert!(
        errors.iter().any(|message| message.starts_with(
            "E0714 component 'api' case store 'durableObjects' needs a `api -> cloudflare.durableObjects` mapping"
        )),
        "{errors:?}"
    );
}

#[test]
fn postgres_at_the_edge_without_hyperdrive_is_refused_by_name() {
    let source = cloudflare_fixture().replace("        database -> cloudflare.hyperdrive\n", "");
    let compilation = compile_at(CLOUDFLARE, &source);
    let errors = errors(&compilation);
    assert!(
        errors.contains(
            &"E0715 database 'db' engine 'postgres' is not available on target 'cloudflareWorkers'"
                .to_string()
        ),
        "{errors:?}"
    );
    assert!(
        errors.contains(
            &"E0714 component 'api' case store 'postgres' is not available on target \
              'cloudflareWorkers'"
                .to_string()
        ),
        "{errors:?}"
    );
    assert!(
        helps(&compilation)
            .iter()
            .any(|help| help.contains("`database -> cloudflare.hyperdrive` mapping")),
        "{:?}",
        helps(&compilation)
    );
}

#[test]
fn hyperdrive_admits_only_an_external_postgres() {
    let source = cloudflare_fixture().replace(
        "        db.engine: postgres\n",
        "        db.engine: postgres\n        db.storage: managed\n",
    );
    let errors = errors(&compile_at(CLOUDFLARE, &source));
    assert!(
        errors.contains(
            &"E0715 database 'db' engine 'postgres' is not available on target 'cloudflareWorkers'"
                .to_string()
        ),
        "{errors:?}"
    );
}

#[test]
fn a_postgres_case_store_must_be_a_connected_hyperdrive_database() {
    // The D1 profile maps Hyperdrive too, but the connected database is D1:
    // an explicit postgres store has nothing the Worker can reach.
    let source = cloudflare_fixture()
        .replace(
            "        database -> cloudflare.d1\n",
            "        database -> cloudflare.d1\n        database -> cloudflare.hyperdrive\n",
        )
        .replace(
            "        db.engine: d1\n",
            "        db.engine: d1\n        api.caseStore: postgres\n",
        );
    let errors = errors(&compile_at(CLOUDFLARE, &source));
    assert!(
        errors.contains(
            &"E0714 component 'api' case store 'postgres' is not available on target \
              'cloudflareWorkers'"
                .to_string()
        ),
        "{errors:?}"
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
            "E0713 component 'api' requires capability '{capability}', which target \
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
        help.contains(
            "`api -> cloudflare.durableObjects` or `api -> cloudflare.workflows` mapping"
        ),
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
            &"E0714 component 'api' case store 'postgres' is not available on target \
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
            "E0714 component 'api' case store 'durableObjects' needs a `api -> cloudflare.durableObjects` mapping"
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
            &"E0714 component 'api' hosts cases but has no case store on target 'kubernetes'"
                .to_string()
        ),
        "{errors:?}"
    );
}
