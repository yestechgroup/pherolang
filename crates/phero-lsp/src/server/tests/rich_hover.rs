//! LSP server tests: the richer hover of ST7 (pherolang#493) over a temp
//! copy of `examples/support` — `.mox` `expr` bodies, the invariants the
//! application's designs declare, and a `.ddd` operation's `when` guard
//! beside its capability, emitted events, and errors.

use super::graph::hover;
use super::*;

use serde_json::json;
use std::path::{Path, PathBuf};
use tower::Service;
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

/// The guard the fixture adds to `resolveTicket` (the example has none).
const GUARD: &str = "internal == false";

/// A temp copy of `examples/support`; removed on drop.
struct Support {
    dir: PathBuf,
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

impl Support {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("phero-lsp-rich-hover-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        copy_tree(&repo.join("examples/support"), &dir);
        let ddd = dir.join("support.ddd");
        let text = std::fs::read_to_string(&ddd).unwrap().replace(
            "emits TicketResolved { state = TicketState.Resolved; };",
            &format!("emits TicketResolved {{ state = TicketState.Resolved; }} when ({GUARD});"),
        );
        assert!(
            text.contains(GUARD),
            "the example still has the guarded operation"
        );
        std::fs::write(ddd, text).unwrap();
        Support { dir }
    }

    fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(self.dir.join(name)).unwrap()
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap()
    }
}

impl Drop for Support {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Opens one file, draining the capacity-one socket concurrently.
async fn open_file(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    uri: &Uri,
    text: &str,
) {
    let open = service.call(
        jsonrpc::Request::build("textDocument/didOpen")
            .params(json!({
                "textDocument": {
                    "uri": uri.as_str(),
                    "languageId": "plaintext",
                    "version": 1,
                    "text": text,
                }
            }))
            .finish(),
    );
    let drain = drain_socket(socket);
    let (opened, _) = tokio::join!(open, drain);
    opened.unwrap();
    drain_socket(socket).await;
}

fn at(text: &str, needle: &str, into: u32) -> Position {
    let (line, character) = pos_of(text, needle, 0);
    Position::new(line, character + into)
}

#[tokio::test]
async fn mox_hover_shows_expr_bodies_and_design_invariants() {
    let support = Support::new("mox");
    let (mut service, mut socket) =
        initialized_service_on(std::sync::Arc::new(phero_driver::host_fs::DiskFs)).await;
    let uri = support.uri("support.mox");
    let text = support.text("support.mox");
    open_file(&mut service, &mut socket, &uri, &text).await;

    // A derived feature shows its expression.
    let markdown = hover(&mut service, &uri, at(&text, "needsRefund", 1))
        .await
        .expect("the derived feature hovers");
    assert!(
        markdown.starts_with("**needsRefund**: boolean\nderived\n\n```mox\nrefundCents > 0\n```"),
        "{markdown}"
    );

    // An operation with an `expr` body shows its signature, then the body.
    let markdown = hover(&mut service, &uri, at(&text, "raiseRefund", 1))
        .await
        .expect("the operation hovers");
    assert!(
        markdown.starts_with(
            "**raiseRefund**(cents: int) -> boolean\n[expr] operation\n\n```mox\nrefundCents + cents <= 5000\n```"
        ),
        "{markdown}"
    );

    // The class lists the invariants its designs declare, with the file.
    let markdown = hover(&mut service, &uri, at(&text, "class Ticket", 6))
        .await
        .expect("the class hovers");
    assert!(
        markdown.starts_with("**class Ticket**\ninvariant `refundCents >= 0` · `support.ddd`"),
        "{markdown}"
    );

    // A feature an invariant mentions carries it; one it does not, not.
    let markdown = hover(&mut service, &uri, at(&text, "int refundCents", 4))
        .await
        .expect("the feature hovers");
    assert!(
        markdown.starts_with("**refundCents**: int\nattribute\ninvariant `refundCents >= 0`"),
        "{markdown}"
    );
    let markdown = hover(&mut service, &uri, at(&text, "String title", 7))
        .await
        .expect("the feature hovers");
    assert!(!markdown.contains("invariant"), "{markdown}");
}

#[tokio::test]
async fn ddd_operation_hover_shows_its_guard_capability_events_and_errors() {
    let support = Support::new("ddd");
    let (mut service, mut socket) =
        initialized_service_on(std::sync::Arc::new(phero_driver::host_fs::DiskFs)).await;
    let uri = support.uri("support.ddd");
    let text = support.text("support.ddd");
    open_file(&mut service, &mut socket, &uri, &text).await;

    let markdown = hover(&mut service, &uri, at(&text, "resolveTicket(", 1))
        .await
        .expect("the operation hovers");
    assert!(markdown.contains("carries `"), "{markdown}");
    assert!(markdown.contains("ResolveTicket`"), "{markdown}");
    assert!(markdown.contains("emits `"), "{markdown}");
    assert!(markdown.contains("TicketResolved`"), "{markdown}");
    assert!(markdown.contains(&format!("when `{GUARD}`")), "{markdown}");

    // Errors are the artifact's resolved set: the prelude `NotFound` has
    // no graph node, but it is still listed, with its scope.
    let markdown = hover(&mut service, &uri, at(&text, "raiseRefund(", 1))
        .await
        .expect("the throwing operation hovers");
    assert!(
        markdown.contains("\nthrows `NotFound` (prelude)"),
        "{markdown}"
    );
    let markdown = hover(&mut service, &uri, at(&text, "updateTicket(", 1))
        .await
        .expect("the throwing operation hovers");
    assert!(
        markdown.contains("\nthrows `NotFound` (prelude), `TicketAlreadyResolved` ("),
        "{markdown}"
    );

    // A design's class reference shows the design's invariants too.
    let markdown = hover(&mut service, &uri, at(&text, "value RefundDecision", 7))
        .await
        .expect("the value design's class hovers");
    assert!(
        markdown.contains("invariant `cents >= 0` · `support.ddd`"),
        "{markdown}"
    );
}

#[tokio::test]
async fn ddd_guards_and_invariants_hint_their_subexpression_types() {
    let support = Support::new("inlay");
    let (mut service, mut socket, _) =
        initialized_service_with_options(json!({"inlayHints": true})).await;
    let uri = support.uri("support.ddd");
    let text = support.text("support.ddd");
    open_file(&mut service, &mut socket, &uri, &text).await;
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/inlayHint")
                .params(json!({
                    "textDocument": {"uri": uri.as_str()},
                    "range": {"start": {"line": 0, "character": 0},
                              "end": {"line": 9999, "character": 0}},
                }))
                .id(78)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let hints: Vec<InlayHint> = serde_json::from_value(body.expect("no error")).unwrap();
    let map = PositionMap::new(&text);
    let labelled: Vec<(String, String)> = hints
        .iter()
        .map(|hint| {
            let end = map.offset_for(hint.position);
            let line_start = text[..end].rfind('\n').map_or(0, |at| at + 1);
            let label = match &hint.label {
                InlayHintLabel::String(label) => label.clone(),
                other => panic!("{other:?}"),
            };
            (text[line_start..end].trim().to_string(), label)
        })
        .collect();
    // The guard the fixture adds, and the example's invariants.
    assert!(
        labelled
            .iter()
            .any(|(before, label)| before.ends_with("when (internal") && label == ": boolean"),
        "{labelled:#?}"
    );
    assert!(
        labelled
            .iter()
            .any(|(before, label)| before == "invariant refundCents" && label == ": int"),
        "{labelled:#?}"
    );
    assert!(
        labelled
            .iter()
            .any(|(before, label)| before == "invariant cents" && label == ": int"),
        "{labelled:#?}"
    );
}
