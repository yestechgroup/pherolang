//! LSP server tests: basics.

//! The behavior tests: in-process via `LspService` and a client
//! socket (`tower-lsp` 0.20). The client channel has capacity one —
//! tests must interleave reads (`next_publish`/`drain_socket`) with
//! opens or the server's publish send deadlocks the handler.

use super::*;

use serde_json::json;
use tower::{Service, ServiceExt};
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

#[tokio::test]
async fn initialize_declares_exactly_the_pherolang_capabilities() {
    let (mut service, _socket) = LspService::new(PheroBackend::new);
    let response = service
        .ready()
        .await
        .unwrap()
        .call(
            jsonrpc::Request::build("initialize")
                .params(json!({"capabilities": {}}))
                .id(1)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let result = response.result().unwrap();
    assert_eq!(
        result["capabilities"],
        json!({
            // A client that offers nothing gets the protocol's UTF-16.
            "positionEncoding": "utf-16",
            "textDocumentSync": 2, // INCREMENTAL
            "completionProvider": {"triggerCharacters": [".", "[", " "]},
            "hoverProvider": true,
            "documentSymbolProvider": true,
            "workspaceSymbolProvider": true,
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "definitionProvider": true,
            "referencesProvider": true,
            "renameProvider": true,
            "documentFormattingProvider": true,
            "semanticTokensProvider": {
                "legend": {
                    "tokenTypes": [
                        "keyword",
                        "type",
                        "function",
                        "namespace",
                        "variable",
                        "parameter",
                        "property",
                        "string",
                        "number",
                        "comment",
                        "operator",
                        "decorator",
                        "enumMember",
                    ],
                    "tokenModifiers": [
                        "declaration",
                        "definition",
                        "readonly",
                        "deprecated",
                        "documentation",
                        "defaultLibrary",
                    ],
                },
                "full": true,
            },
        }),
        "capabilities must match the pherolang feature set exactly"
    );
}

#[tokio::test]
async fn did_open_publishes_the_flagship_diagnostic_at_the_right_range() {
    let (mut service, mut socket) = initialized_service().await;
    open(&mut service, BROKEN).await;

    let publish = next_publish(&mut socket, &uri())
        .await
        .expect("publishDiagnostics after didOpen");
    assert_eq!(publish.version, Some(1));
    assert_eq!(publish.diagnostics.len(), 1, "one error on {BROKEN:?}");
    let diagnostic = &publish.diagnostics[0];
    assert_eq!(
        diagnostic.range,
        Range {
            start: Position {
                line: 4,
                character: 14
            }, // `Book` in `class Shelf { Book oops }`
            end: Position {
                line: 4,
                character: 18
            },
        }
    );
    assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::ERROR));
    assert_eq!(diagnostic.source, Some("pherolang".to_string()));
    assert_eq!(
        diagnostic.message,
        "feature 'oops' has class type 'Book'\nhint: did you mean `contains Book[..] oops` \
             or `refers Book[..] oops`?"
    );
    assert_eq!(
        diagnostic.code,
        Some(NumberOrString::String("attributeWithClassType".to_string()))
    );
    let data = diagnostic.data.as_ref().expect("structured code data");
    assert_eq!(data["attributeWithClassType"]["feature"], "oops");
    assert_eq!(data["attributeWithClassType"]["class"], "Book");
}

#[tokio::test]
async fn fixing_the_document_publishes_clean_diagnostics() {
    let (mut service, mut socket) = initialized_service().await;
    open(&mut service, BROKEN).await;
    let publish = next_publish(&mut socket, &uri())
        .await
        .expect("first publish");
    assert_eq!(publish.diagnostics.len(), 1);

    service
            .call(
                jsonrpc::Request::build("textDocument/didChange")
                    .params(json!({
                        "textDocument": {"uri": uri(), "version": 2},
                        "contentChanges": [
                            {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "text": "junk"},
                            {"text": FIXED},
                        ],
                    }))
                    .finish(),
            )
            .await
            .unwrap();

    let publish = next_publish(&mut socket, &uri())
        .await
        .expect("publish after didChange");
    assert_eq!(publish.version, Some(2));
    assert!(
        publish.diagnostics.is_empty(),
        "expected clean diagnostics, got {:?}",
        publish.diagnostics
    );
}

#[tokio::test]
async fn closing_the_document_publishes_empty_diagnostics() {
    let (mut service, mut socket) = initialized_service().await;
    open(&mut service, BROKEN).await;
    next_publish(&mut socket, &uri())
        .await
        .expect("open publish");

    service
        .call(
            jsonrpc::Request::build("textDocument/didClose")
                .params(json!({"textDocument": {"uri": uri()}}))
                .finish(),
        )
        .await
        .unwrap();

    let publish = next_publish(&mut socket, &uri())
        .await
        .expect("close publish");
    assert!(publish.diagnostics.is_empty());
}

/// RN15: a client that lists `utf-8` gets it; one that lists only `utf-16`
/// keeps the protocol default.
#[tokio::test]
async fn initialize_negotiates_utf8_when_the_client_offers_it() {
    for (offered, expected) in [
        (json!(["utf-16", "utf-8"]), "utf-8"),
        (json!(["utf-16"]), "utf-16"),
    ] {
        let (mut service, _socket) = LspService::new(PheroBackend::new);
        let response = service
            .ready()
            .await
            .unwrap()
            .call(
                jsonrpc::Request::build("initialize")
                    .params(json!({"capabilities": {"general": {"positionEncodings": offered}}}))
                    .id(1)
                    .finish(),
            )
            .await
            .unwrap()
            .unwrap();
        let result = response.result().unwrap();
        assert_eq!(result["capabilities"]["positionEncoding"], expected);
    }
}
