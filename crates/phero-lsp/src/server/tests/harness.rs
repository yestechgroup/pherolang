//! The in-process LSP test harness: a connected `LspService` pair and
//! the socket-drain helpers the capacity-one client channel demands.

//! The behavior tests: in-process via `LspService` and a client
//! socket (`tower-lsp` 0.20). The client channel has capacity one —
//! tests must interleave reads (`next_publish`/`drain_socket`) with
//! opens or the server's publish send deadlocks the handler.

use futures::StreamExt;

use super::*;

use serde_json::json;
use std::str::FromStr;
use std::time::Duration;
use tower::{Service, ServiceExt};
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

pub(crate) const FIXED: &str =
    "package demo\n\nclass Book { String title }\n\nclass Shelf { String oops }\n";

pub(crate) fn uri() -> Uri {
    Uri::from_str("file:///workspace/shelf.mox").unwrap()
}

/// Builds an initialized `(service, socket)` pair.
pub(crate) async fn initialized_service(
) -> (LspService<PheroBackend>, tower_lsp_server::ClientSocket) {
    let (service, socket, _compile_count) = initialized_service_counted().await;
    (service, socket)
}

/// Builds an initialized pair whose backend reports how many snapshot
/// candidates it has compiled (the incremental-snapshot tests, pherolang#254).
pub(crate) async fn initialized_service_counted() -> (
    LspService<PheroBackend>,
    tower_lsp_server::ClientSocket,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    initialized_service_with(json!({})).await
}

/// Builds an initialized pair for a client declaring `capabilities` (the
/// position-encoding tests offer `utf-8`, RN15), plus its compile counter.
pub(crate) async fn initialized_service_with(
    capabilities: serde_json::Value,
) -> (
    LspService<PheroBackend>,
    tower_lsp_server::ClientSocket,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    let compile_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let backend_count = compile_count.clone();
    let (service, socket) =
        crate::service(move |client| PheroBackend::new_counted(client, backend_count));
    let (service, socket) =
        initialize(service, socket, json!({"capabilities": capabilities})).await;
    (service, socket, compile_count)
}

/// Builds an initialized pair whose backend reads every non-document file
/// through `fs` (ADR 0015, ST2: the browser worker's posture).
pub(crate) async fn initialized_service_on(
    fs: std::sync::Arc<dyn phero_driver::host_fs::HostFs>,
) -> (LspService<PheroBackend>, tower_lsp_server::ClientSocket) {
    let (service, socket) = crate::service(move |client| PheroBackend::with_fs(client, fs));
    initialize(service, socket, json!({"capabilities": {}})).await
}

/// Builds an initialized pair over the disk whose client sends
/// `initialization_options` (ST7: the inlay-hint opt-in), plus the
/// capabilities the server answered with.
pub(crate) async fn initialized_service_with_options(
    initialization_options: serde_json::Value,
) -> (
    LspService<PheroBackend>,
    tower_lsp_server::ClientSocket,
    serde_json::Value,
) {
    let (mut service, socket) = crate::service(|client| {
        PheroBackend::with_fs(client, std::sync::Arc::new(phero_driver::host_fs::DiskFs))
    });
    let response = service
        .ready()
        .await
        .unwrap()
        .call(
            jsonrpc::Request::build("initialize")
                .params(json!({
                    "capabilities": {},
                    "initializationOptions": initialization_options,
                }))
                .id(1)
                .finish(),
        )
        .await
        .unwrap();
    let (_, body) = response.unwrap().into_parts();
    let capabilities = body.expect("initialize succeeds")["capabilities"].clone();
    let mut socket = socket;
    service
        .call(
            jsonrpc::Request::build("initialized")
                .params(json!({}))
                .finish(),
        )
        .await
        .unwrap();
    drain_socket(&mut socket).await;
    (service, socket, capabilities)
}

/// Runs the `initialize`/`initialized` handshake and drains its output.
async fn initialize(
    mut service: LspService<PheroBackend>,
    mut socket: tower_lsp_server::ClientSocket,
    params: serde_json::Value,
) -> (LspService<PheroBackend>, tower_lsp_server::ClientSocket) {
    let response = service
        .ready()
        .await
        .unwrap()
        .call(
            jsonrpc::Request::build("initialize")
                .params(params)
                .id(1)
                .finish(),
        )
        .await
        .unwrap();
    let (_, body) = response.unwrap().into_parts();
    assert!(body.is_ok(), "initialize failed: {body:?}");
    service
        .call(
            jsonrpc::Request::build("initialized")
                .params(json!({}))
                .finish(),
        )
        .await
        .unwrap();
    // Drain any notification produced during initialization.
    drain_socket(&mut socket).await;
    (service, socket)
}

/// Reads and discards everything currently queued on the socket.
pub(crate) async fn drain_socket(socket: &mut tower_lsp_server::ClientSocket) {
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(50), socket.next()).await {}
}

/// The next `publishDiagnostics` for `uri`, or `None` on timeout.
pub(crate) async fn next_publish(
    socket: &mut tower_lsp_server::ClientSocket,
    target: &Uri,
) -> Option<PublishDiagnosticsParams> {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(2), socket.next())
            .await
            .ok()??;
        if message.method() == "textDocument/publishDiagnostics" {
            let params: PublishDiagnosticsParams =
                serde_json::from_value(message.params().cloned().unwrap()).unwrap();
            if &params.uri == target {
                return Some(params);
            }
        }
    }
}

pub(crate) async fn open(service: &mut LspService<PheroBackend>, text: &str) {
    service
        .call(
            jsonrpc::Request::build("textDocument/didOpen")
                .params(json!({
                    "textDocument": {
                        "uri": uri(),
                        "languageId": "mox",
                        "version": 1,
                        "text": text,
                    }
                }))
                .finish(),
        )
        .await
        .unwrap();
}

/// Opens a document at an arbitrary URI (extension decides the surface).
pub(crate) async fn open_at(service: &mut LspService<PheroBackend>, uri: &Uri, text: &str) {
    service
        .call(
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
        )
        .await
        .unwrap();
}

pub(crate) fn pos_of(text: &str, needle: &str, nth: usize) -> (u32, u32) {
    let map = PositionMap::new(text);
    let (offset, _) = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("no occurrence {nth} of '{needle}'"));
    let position = map.position_for(offset);
    (position.line, position.character)
}

pub(crate) const BROKEN: &str =
    "package demo\n\nclass Book { String title }\n\nclass Shelf { Book oops }\n";

pub(crate) const LIBRARY: &str = r#"package nz.example.library

enum BookCategory {
    Mystery as "M" = 0
    ScienceFiction as "S" = 1
}

type Date wraps opaque {
    rust   "chrono::NaiveDate"
}

class Library {
    String name
    contains Book[] books opposite library

    op Book getBook(String title)
}

class Book {
    container Library library opposite books
    String title
    int pages
    Date copyright
    BookCategory category
    refers Writer[] authors opposite books
    derived String citation
}

class Writer {
    String name
    refers Book[] books opposite authors
}
"#;
