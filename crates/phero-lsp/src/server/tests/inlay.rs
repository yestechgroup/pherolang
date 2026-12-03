//! LSP server tests: type inlay hints (ST7, pherolang#493) — opt-in, the
//! compiler's own types, one per end position, literals unhinted.

use super::*;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tower::Service;
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

/// A one-directory domain + policy + design, written to a temp dir.
const MOX: &str = "package demo\n\n\
class Ticket {\n\
\x20   id String ticketNo\n\
\x20   int refundCents\n\
\x20   boolean internal\n\
\x20   derived boolean needsRefund {\n\
\x20       expr { refundCents > 0 }\n\
\x20   }\n\
\x20   op boolean raise(int cents) {\n\
\x20       expr { refundCents + cents <= 5000 }\n\
\x20   }\n\
}\n";

const ACTOR: &str = "import \"model.mox\"\n\n\
actors Desk {\n\
\x20   actor Helper\n\
\x20   capability Resolve on Ticket\n\n\
\x20   grant Helper {\n\
\x20       permit Resolve when (refundCents > 0 && !internal)\n\
\x20   }\n\
}\n";

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("phero-lsp-inlay-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("model.mox"), MOX).unwrap();
        std::fs::write(dir.join("desk.actor"), ACTOR).unwrap();
        Dir(dir)
    }

    fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(Path::new(&self.0).join(name)).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

/// The hints over the whole document as `(written text before the hint,
/// label)`: the text is the word the hint follows, for readable asserts.
async fn hints(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
    text: &str,
) -> Option<Vec<(String, String)>> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/inlayHint")
                .params(json!({
                    "textDocument": {"uri": uri.as_str()},
                    "range": {"start": {"line": 0, "character": 0},
                              "end": {"line": 999, "character": 0}},
                }))
                .id(77)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let value = body.expect("inlayHint must not error");
    if value.is_null() {
        return None;
    }
    let hints: Vec<InlayHint> = serde_json::from_value(value).unwrap();
    let map = PositionMap::new(text);
    Some(
        hints
            .into_iter()
            .map(|hint| {
                let end = map.offset_for(hint.position);
                let start = text[..end]
                    .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .map_or(0, |at| at + 1);
                let label = match hint.label {
                    InlayHintLabel::String(label) => label,
                    other => panic!("a string label, got {other:?}"),
                };
                assert_eq!(hint.kind, Some(InlayHintKind::TYPE));
                (text[start..end].to_string(), label)
            })
            .collect(),
    )
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(word, label)| (word.to_string(), label.to_string()))
        .collect()
}

#[tokio::test]
async fn inlay_hints_are_off_unless_the_client_opts_in() {
    let dir = Dir::new("off");
    let (mut service, mut socket, capabilities) =
        initialized_service_with_options(Value::Null).await;
    assert_eq!(
        capabilities.get("inlayHintProvider"),
        None,
        "not advertised"
    );
    let uri = dir.uri("model.mox");
    open_file(&mut service, &mut socket, &uri, MOX).await;
    assert_eq!(hints(&mut service, &uri, MOX).await, None);
}

#[tokio::test]
async fn mox_expr_bodies_hint_their_subexpression_types() {
    let dir = Dir::new("mox");
    let (mut service, mut socket, capabilities) =
        initialized_service_with_options(json!({"inlayHints": true})).await;
    assert_eq!(capabilities["inlayHintProvider"], json!(true));
    let uri = dir.uri("model.mox");
    open_file(&mut service, &mut socket, &uri, MOX).await;
    assert_eq!(
        hints(&mut service, &uri, MOX).await.expect("hints"),
        pairs(&[
            ("refundCents", ": int"),
            ("refundCents", ": int"),
            ("cents", ": int"),
        ]),
        "names are hinted, literals and enclosing expressions are not"
    );
}

#[tokio::test]
async fn actor_when_conditions_hint_their_subexpression_types() {
    let dir = Dir::new("actor");
    let (mut service, mut socket, _) =
        initialized_service_with_options(json!({"inlayHints": {"types": true}})).await;
    let uri = dir.uri("desk.actor");
    open_file(&mut service, &mut socket, &uri, ACTOR).await;
    assert_eq!(
        hints(&mut service, &uri, ACTOR).await.expect("hints"),
        pairs(&[("refundCents", ": int"), ("internal", ": boolean")])
    );
}
