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

/// A temp directory holding a copy of `examples/support`; removed on drop.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "phero-lsp-republish-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("a clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let support = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/support");
        copy_tree(&support, &dir);
        Scratch { dir }
    }

    fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(self.dir.join(name)).expect("a file uri")
    }

    fn text(&self, name: &str) -> String {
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
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Drives `request` to completion while reading the socket, then drains
/// what is still queued; returns every publish, keyed by URI (the last
/// publish per URI wins), with the total publish count. Reading until the
/// request completes (not until a quiet gap) keeps a slow compile from
/// blocking the server's send on the capacity-one socket.
async fn with_publishes<F: std::future::Future>(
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
async fn open_file(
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
async fn change_file(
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
