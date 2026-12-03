//! LSP server tests: an edit republishes the open documents of the changed
//! file's application (ADR 0015, ST4 — pherolang#490).
//!
//! A `.actor` policy or `.ddd` design compiles against the `.mox` it
//! imports, so breaking the domain must refresh their diagnostics straight
//! away, not on their next edit. The tests open the `examples/support`
//! domain, policy and design, break the domain, and expect the dependents'
//! publishes to carry the failure; a fix clears them again. A document
//! outside the application (another directory's file) is never republished.
//!
//! The Studio's guided scenarios (ST5, `site/data/studio/scenarios.json`)
//! run here too: with every file of the example open, each scenario's
//! edits must light up exactly the files the CLI pins, each carrying its
//! pinned codes — the editor and `pherolang check` tell one story.
//!
//! The in-process harness has a capacity-one client socket: every request is
//! joined with a reader that collects every publish until the socket is
//! quiet.

use super::*;

use futures::StreamExt;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tower::{Service, ServiceExt};
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

/// A temp tree laid out like the repository — `examples/support` plus the
/// `patterns/ifml` library `support.ifml` composes — removed on drop.
pub(super) struct Scratch {
    root: PathBuf,
    dir: PathBuf,
}

impl Scratch {
    pub(super) fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "phero-lsp-republish-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("a clock")
                .as_nanos()
        ));
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = root.join("examples/support");
        copy_tree(&repo.join("examples/support"), &dir);
        copy_tree(&repo.join("patterns/ifml"), &root.join("patterns/ifml"));
        Scratch { root, dir }
    }

    pub(super) fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(self.dir.join(name)).expect("a file uri")
    }

    pub(super) fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name))
            .unwrap_or_else(|error| panic!("read {name}: {error}"))
    }
}

/// Copies the whole example: the design owns its case and reads the decision
/// tables, so a partial copy would not open clean.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("mkdir");
    for entry in std::fs::read_dir(from).expect("read the example") {
        let path = entry.expect("an entry").path();
        let target = to.join(path.file_name().expect("a name"));
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target)
                .unwrap_or_else(|error| panic!("copy {}: {error}", path.display()));
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Drives `request` to completion while reading the socket, then drains
/// what is still queued; returns every publish, keyed by URI (the last
/// publish per URI wins), with the total publish count. Reading until the
/// request completes (not until a quiet gap) keeps a slow compile from
/// blocking the server's send on the capacity-one socket.
pub(super) async fn with_publishes<F: std::future::Future>(
    socket: &mut tower_lsp_server::ClientSocket,
    request: F,
) -> (F::Output, BTreeMap<String, Vec<Diagnostic>>, usize) {
    let mut publishes = BTreeMap::new();
    let mut count = 0;
    let mut record = |message: tower_lsp_server::jsonrpc::Request| {
        if message.method() == "textDocument/publishDiagnostics" {
            let params: PublishDiagnosticsParams =
                serde_json::from_value(message.params().cloned().unwrap()).unwrap();
            publishes.insert(params.uri.to_string(), params.diagnostics);
            count += 1;
        }
    };
    let mut request = std::pin::pin!(request);
    let output = loop {
        tokio::select! {
            output = &mut request => break output,
            Some(message) = socket.next() => record(message),
        }
    };
    while let Ok(Some(message)) =
        tokio::time::timeout(Duration::from_millis(100), socket.next()).await
    {
        record(message);
    }
    (output, publishes, count)
}

/// Opens one scratch file and returns every publish it provokes.
pub(super) async fn open_file(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    scratch: &Scratch,
    name: &str,
) -> BTreeMap<String, Vec<Diagnostic>> {
    let uri = scratch.uri(name);
    let text = scratch.text(name);
    let ((), publishes, _) = with_publishes(socket, open_at(service, &uri, &text)).await;
    publishes
}

/// Replaces one open document's text and returns every publish it provokes.
pub(super) async fn change_file(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    uri: &Uri,
    version: i32,
    text: &str,
) -> (BTreeMap<String, Vec<Diagnostic>>, usize) {
    let change = service.ready().await.unwrap().call(
        jsonrpc::Request::build("textDocument/didChange")
            .params(json!({
                "textDocument": {"uri": uri.as_str(), "version": version},
                "contentChanges": [{"text": text}],
            }))
            .finish(),
    );
    let (result, publishes, count) = with_publishes(socket, change).await;
    result.unwrap();
    (publishes, count)
}

/// The domain with its `Ticket` class renamed, so every reference to it in
/// the policy and the design stops resolving.
fn broken_domain(scratch: &Scratch) -> String {
    let text = scratch.text("support.mox");
    assert!(text.contains("class Ticket"), "the fixture declares Ticket");
    text.replace("class Ticket", "class Tickett")
}

#[tokio::test]
async fn breaking_the_domain_republishes_the_open_policy_and_design() {
    let scratch = Scratch::new("break");
    let (mut service, mut socket) = initialized_service().await;
    for name in ["support.mox", "support.actor", "support.ddd"] {
        let publishes = open_file(&mut service, &mut socket, &scratch, name).await;
        let own = publishes
            .get(scratch.uri(name).as_str())
            .unwrap_or_else(|| panic!("the open of {name} publishes"));
        assert!(own.is_empty(), "{name} opens clean: {own:?}");
    }

    let mox = scratch.uri("support.mox");
    let (publishes, count) =
        change_file(&mut service, &mut socket, &mox, 2, &broken_domain(&scratch)).await;
    assert_eq!(
        count, 3,
        "one publish each for the domain, policy and design"
    );
    for name in ["support.actor", "support.ddd"] {
        let diagnostics = publishes
            .get(scratch.uri(name).as_str())
            .unwrap_or_else(|| panic!("{name} is republished: {publishes:?}"));
        assert!(
            !diagnostics.is_empty(),
            "{name} sees the broken domain straight away"
        );
    }

    // The fix clears the dependents again.
    let (publishes, count) = change_file(
        &mut service,
        &mut socket,
        &mox,
        3,
        &scratch.text("support.mox"),
    )
    .await;
    assert_eq!(count, 3);
    for (uri, diagnostics) in &publishes {
        assert!(
            diagnostics.is_empty(),
            "{uri} is clean again: {diagnostics:?}"
        );
    }
}

#[tokio::test]
async fn a_document_outside_the_application_is_not_republished() {
    let scratch = Scratch::new("outside");
    let other = Scratch::new("outside-other");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &scratch, "support.mox").await;
    open_file(&mut service, &mut socket, &other, "support.actor").await;

    let mox = scratch.uri("support.mox");
    let (publishes, count) =
        change_file(&mut service, &mut socket, &mox, 2, &broken_domain(&scratch)).await;
    assert_eq!(count, 1, "only the changed domain publishes: {publishes:?}");
    assert!(publishes.contains_key(mox.as_str()));
}

#[tokio::test]
async fn editing_the_policy_never_republishes_the_domain() {
    let scratch = Scratch::new("policy");
    let (mut service, mut socket) = initialized_service().await;
    for name in ["support.mox", "support.actor", "support.ddd"] {
        open_file(&mut service, &mut socket, &scratch, name).await;
    }
    let actor = scratch.uri("support.actor");
    let (publishes, _) = change_file(
        &mut service,
        &mut socket,
        &actor,
        2,
        &format!("{}\n", scratch.text("support.actor")),
    )
    .await;
    assert!(
        !publishes.contains_key(scratch.uri("support.mox").as_str()),
        "a domain compile reads no sibling surface: {publishes:?}"
    );
    assert!(publishes.contains_key(actor.as_str()));
}

/// The surface files directly under the example, by name.
pub(super) fn surface_names(scratch: &Scratch) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(&scratch.dir)
        .expect("read the example")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?.to_string();
            (path.is_file() && crate::server::surface_of_path(&path).is_some()).then_some(name)
        })
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn studio_scenarios_light_up_the_files_the_cli_pins() {
    let data: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../site/data/studio/scenarios.json"),
        )
        .expect("read the scenarios"),
    )
    .expect("the scenarios parse");
    for scenario in data["scenarios"].as_array().expect("a scenario list") {
        let id = scenario["id"].as_str().expect("an id");
        let scratch = Scratch::new(id);
        let (mut service, mut socket) = initialized_service().await;
        let names = surface_names(&scratch);
        let mut latest: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
        for name in &names {
            latest.extend(open_file(&mut service, &mut socket, &scratch, name).await);
        }
        let dirty: Vec<&String> = latest
            .iter()
            .filter(|(_, diagnostics)| !diagnostics.is_empty())
            .map(|(uri, _)| uri)
            .collect();
        assert!(dirty.is_empty(), "{id}: the example opens clean: {dirty:?}");

        let file = scenario["file"].as_str().expect("a file");
        let mut text = scratch.text(file);
        for edit in scenario["edits"].as_array().expect("edits") {
            let find = edit["find"].as_str().expect("find");
            assert_eq!(
                text.matches(find).count(),
                1,
                "{id}: `find` is unique: {find:?}"
            );
            text = text.replacen(find, edit["replace"].as_str().expect("replace"), 1);
        }
        let (publishes, _) =
            change_file(&mut service, &mut socket, &scratch.uri(file), 2, &text).await;
        latest.extend(publishes);

        let mut observed: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in &names {
            let diagnostics = &latest[scratch.uri(name).as_str()];
            if !diagnostics.is_empty() {
                observed.insert(
                    name.clone(),
                    diagnostics.iter().map(|d| d.message.clone()).collect(),
                );
            }
        }
        let expected = scenario["expect"].as_object().expect("an expect map");
        assert_eq!(
            observed.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "{id}: the files with problems: {observed:#?}"
        );
        for (name, codes) in expected {
            for code in codes.as_array().expect("codes") {
                let code = code.as_str().expect("a code");
                assert!(
                    observed[name].iter().any(|message| message.contains(code)),
                    "{id}: {name} reports {code}: {:#?}",
                    observed[name]
                );
            }
        }
    }
}
