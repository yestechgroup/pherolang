//! Transport bindings in `.deploy` (pherolang#462): a profile's
//! `transports { <channel> -> <transport> }` block over imported `.evt`
//! contracts. The conformance file `tests/conformance/deploy/evented.deploy`
//! is byte-pinned against its golden artifact; the negative cases pin
//! E0700–E0703.
//!
//! Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver --test
//! deploy_transports`.

use std::path::{Path, PathBuf};

use phero_driver::{compile_deploy_str, compile_evt_str, CompileInputs};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .canonicalize()
        .expect("workspace root")
}

const DEPLOY_PATH: &str = "tests/conformance/deploy/evented.deploy";
const ARTIFACT_PATH: &str = "tests/conformance/deploy/evented.deploy.json";

/// The conformance order contract, compiled, keyed by `key`.
fn orders_contract(key: &str) -> (String, phero_ir::events::EventModel) {
    let dir = workspace_root().join("tests/conformance/events");
    let source = std::fs::read_to_string(dir.join("orders.evt")).expect("read orders.evt");
    let domain = std::fs::read_to_string(dir.join("orders.mox")).expect("read orders.mox");
    let compilation = compile_evt_str(
        "orders.evt",
        &source,
        &CompileInputs::from_domains(&[("orders.mox".to_string(), domain)]),
    );
    (
        key.to_string(),
        compilation.model.expect("orders contract compiles"),
    )
}

fn compile_with_events(
    events: Vec<(String, phero_ir::events::EventModel)>,
    source: &str,
) -> phero_driver::DeployCompilation {
    compile_deploy_str(
        "bad.deploy",
        source,
        &CompileInputs::new().with_events(events),
    )
}

#[test]
fn conformance_transports_match_the_golden_artifact() {
    let deploy = workspace_root().join(DEPLOY_PATH);
    let source = std::fs::read_to_string(&deploy).expect("read evented.deploy");
    let contract = deploy
        .parent()
        .expect("deploy dir")
        .join("../events/orders.evt")
        .display()
        .to_string();
    let compilation = compile_deploy_str(
        deploy.to_str().expect("utf-8 path"),
        &source,
        &CompileInputs::new().with_events([orders_contract(&contract)]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        compilation.diagnostics
    );
    let model = compilation.model.expect("deploy artifact");
    let cluster = &model.profiles[0];
    assert_eq!(
        cluster.transports,
        [phero_ir::deploy::DeployTransport {
            channel: "orders".to_string(),
            contract: "../events/orders.evt".to_string(),
            transport: "kafka".to_string(),
        }]
    );
    assert_eq!(model.profiles[1].transports[0].transport, "cloudflare.queues");

    let json = model.to_json_pretty().expect("serialize");
    let artifact = workspace_root().join(ARTIFACT_PATH);
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::write(&artifact, &json).expect("write golden");
        return;
    }
    let expected = std::fs::read_to_string(&artifact).unwrap_or_else(|_| {
        panic!(
            "missing golden {}; regenerate with PHERO_UPDATE_FIXTURES=1",
            artifact.display()
        )
    });
    assert_eq!(json, expected, "{DEPLOY_PATH} drifted from its golden");
}

fn single_message(compilation: &phero_driver::DeployCompilation, code: &str) -> String {
    let messages: Vec<&str> = compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.as_str())
        .filter(|message| message.starts_with(code))
        .collect();
    assert_eq!(messages.len(), 1, "{:?}", compilation.diagnostics);
    messages[0].to_string()
}

const PROFILE_HEAD: &str = "import \"orders.evt\"\n\nprofile p {\n    target: kubernetes\n";

#[test]
fn an_unknown_or_ambiguous_channel_is_e0700() {
    let compilation = compile_with_events(
        vec![orders_contract("orders.evt")],
        &format!("{PROFILE_HEAD}    transports {{\n        order -> kafka\n    }}\n}}\n"),
    );
    assert!(compilation.model.is_none());
    assert_eq!(
        single_message(&compilation, "E0700"),
        "E0700 unknown channel 'order' in transports of profile 'p'"
    );

    let compilation = compile_with_events(
        vec![orders_contract("orders.evt"), orders_contract("more.evt")],
        &format!(
            "import \"orders.evt\"\nimport \"more.evt\"\n\nprofile p {{\n    target: kubernetes\n    \
             transports {{\n        orders -> kafka\n    }}\n}}\n"
        ),
    );
    assert_eq!(
        single_message(&compilation, "E0700"),
        "E0700 ambiguous channel 'orders' in transports of profile 'p'"
    );
    // The contract stem qualifies it.
    let compilation = compile_with_events(
        vec![orders_contract("orders.evt"), orders_contract("more.evt")],
        &format!(
            "import \"orders.evt\"\nimport \"more.evt\"\n\nprofile p {{\n    target: kubernetes\n    \
             transports {{\n        more.orders -> kafka\n    }}\n}}\n"
        ),
    );
    let model = compilation.model.expect("qualified channel resolves");
    assert_eq!(model.profiles[0].transports[0].contract, "more.evt");
}

#[test]
fn a_channel_bound_twice_is_e0701() {
    let compilation = compile_with_events(
        vec![orders_contract("orders.evt")],
        &format!(
            "{PROFILE_HEAD}    transports {{\n        orders -> kafka\n        orders -> nats\n    \
             }}\n}}\n"
        ),
    );
    assert_eq!(
        single_message(&compilation, "E0701"),
        "E0701 channel 'orders' is bound twice in transports of profile 'p'"
    );
}

#[test]
fn a_transport_the_target_does_not_offer_is_e0702() {
    let compilation = compile_with_events(
        vec![orders_contract("orders.evt")],
        &format!(
            "{PROFILE_HEAD}    transports {{\n        orders -> cloudflare.queues\n    }}\n}}\n"
        ),
    );
    assert_eq!(
        single_message(&compilation, "E0702"),
        "E0702 unknown transport 'cloudflare.queues' for target 'kubernetes'"
    );
}

#[test]
fn an_unbound_channel_warns_e0703_only_when_the_profile_binds_transports() {
    let mut contract = orders_contract("orders.evt");
    contract
        .1
        .channels
        .push(phero_ir::events::ChannelDef::new("audit"));
    let compilation = compile_with_events(
        vec![contract.clone()],
        &format!("{PROFILE_HEAD}    transports {{\n        orders -> kafka\n    }}\n}}\n"),
    );
    assert!(compilation.model.is_some(), "a warning keeps the artifact");
    assert_eq!(
        single_message(&compilation, "E0703"),
        "E0703 channel 'audit' has no transport in profile 'p'"
    );

    let compilation = compile_with_events(vec![contract], &format!("{PROFILE_HEAD}}}\n"));
    assert!(compilation.diagnostics.is_empty(), "{:?}", compilation.diagnostics);
}

#[test]
fn an_evt_import_is_a_supported_deploy_import() {
    let compilation = compile_with_events(Vec::new(), "import \"orders.evt\"\n");
    assert_eq!(
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| diagnostic.message.as_str())
            .collect::<Vec<_>>(),
        ["imported file \"orders.evt\" was not provided"]
    );
    assert_eq!(
        compilation.diagnostics[0].1.help.as_deref(),
        Some("imports must name a .ddd design, an .ifml flow, or an .evt contract the host provides")
    );
}
