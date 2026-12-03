//! LSP server tests: `.rosetta` (Rune) documents served from the graph
//! snapshot (RN15, pherolang#406), ported from sigil-lsp's feature suites.
//!
//! The documents live in real scratch directories (a `.rosetta` file
//! compiles with the Rune files around it). The client socket has capacity
//! one: every open/change/close is joined with a concurrent read of what it
//! publishes. Definition targets are the `.rosetta` rows of the
//! `tests/graph.rs` matrix; this file covers the rest.

use super::graph::{definition, document_symbols, hover, location, position, references, rename};
use super::*;

use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use tower::{Service, ServiceExt};
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

/// The base namespace: an annotation, a type and an enum.
pub(super) const RUNE_BASE: &str = r#"namespace demo.base
version "1.0.0"

annotation tagged: <"A tag annotation.">
    note string (0..1) <"The tag note.">

type Party: <"A party.">
    name string (1..1) <"The party name.">

enum Role: <"A party role.">
    BUYER <"Buys.">
    SELLER displayName "Sells"
"#;

/// A namespace importing the base: an attribute of each kind of type, an
/// annotation use, an `extends`, and a built-in type.
pub(super) const RUNE_MAIN: &str = r#"namespace demo.main
version "1.0.0"

import demo.base.*

type Trade: <"A trade.">
    buyer Party (1..1) [tagged note]
    role Role (0..1)
    quantity int (1..1)

type Swap extends Trade:
    leg string (0..*)
"#;

/// A scratch directory holding `.rosetta` documents; removed on drop.
pub(super) struct RuneScratch {
    pub(super) dir: PathBuf,
}

impl RuneScratch {
    /// A directory with `base.rosetta` and `main.rosetta`.
    pub(super) fn new(tag: &str) -> Self {
        let scratch = Self::empty(tag);
        scratch.write("base.rosetta", RUNE_BASE);
        scratch.write("main.rosetta", RUNE_MAIN);
        scratch
    }

    /// An empty directory.
    pub(super) fn empty(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "phero-lsp-rune-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("a clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        RuneScratch {
            dir: std::fs::canonicalize(&dir).expect("a canonical scratch dir"),
        }
    }

    pub(super) fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text)
            .unwrap_or_else(|error| panic!("write {name}: {error}"));
    }

    pub(super) fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(self.dir.join(name)).expect("a file uri")
    }
}

impl Drop for RuneScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Every `publishDiagnostics` queued until the socket goes quiet.
async fn publishes(socket: &mut tower_lsp_server::ClientSocket) -> Vec<PublishDiagnosticsParams> {
    let mut out = Vec::new();
    while let Ok(Some(message)) =
        tokio::time::timeout(Duration::from_millis(300), socket.next()).await
    {
        if message.method() == "textDocument/publishDiagnostics" {
            out.push(serde_json::from_value(message.params().cloned().unwrap()).unwrap());
        }
    }
    out
}

/// The last publish for `uri` among `all`.
fn last_for(all: &[PublishDiagnosticsParams], uri: &Uri) -> Option<Vec<Diagnostic>> {
    all.iter()
        .rev()
        .find(|publish| &publish.uri == uri)
        .map(|publish| publish.diagnostics.clone())
}

/// Opens a document, collecting what it publishes.
pub(super) async fn open_rune(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    uri: &Uri,
    text: &str,
) -> Vec<PublishDiagnosticsParams> {
    let open = open_at(service, uri, text);
    let (_, all) = tokio::join!(open, publishes(socket));
    all
}

/// Sends one `didChange` with `changes` (full or ranged), collecting what it
/// publishes.
async fn change(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    uri: &Uri,
    version: i32,
    changes: serde_json::Value,
) -> Vec<PublishDiagnosticsParams> {
    let request = service.ready().await.unwrap().call(
        jsonrpc::Request::build("textDocument/didChange")
            .params(json!({
                "textDocument": {"uri": uri.as_str(), "version": version},
                "contentChanges": changes,
            }))
            .finish(),
    );
    let (result, all) = tokio::join!(request, publishes(socket));
    result.unwrap();
    all
}

/// One request's result value (`null` included).
async fn request(
    service: &mut LspService<PheroBackend>,
    method: &'static str,
    params: serde_json::Value,
) -> serde_json::Value {
    let response = service
        .call(
            jsonrpc::Request::build(method)
                .params(params)
                .id(500)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    body.unwrap_or_else(|error| panic!("{method} failed: {error:?}"))
}

/// The completion labels at `position`.
async fn completion_labels(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
    position: Position,
) -> Vec<String> {
    let value = request(
        service,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": uri.as_str()},
            "position": {"line": position.line, "character": position.character},
        }),
    )
    .await;
    let response: CompletionResponse = serde_json::from_value(value).expect("a completion list");
    let items = match response {
        CompletionResponse::List(list) => list.items,
        CompletionResponse::Array(items) => items,
    };
    items.into_iter().map(|item| item.label).collect()
}

/// The position just past `needle`'s `nth` occurrence.
fn after(text: &str, needle: &str, nth: usize) -> Position {
    position(text, needle, nth, needle.chars().count())
}

// --- diagnostics -------------------------------------------------------------

#[tokio::test]
async fn a_clean_file_publishes_nothing_and_resolves_an_unopened_sibling() {
    let scratch = RuneScratch::new("clean");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    // `base.rosetta` stays on disk: the pool reads it.
    let all = open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    assert_eq!(last_for(&all, &main), Some(Vec::new()));
}

#[tokio::test]
async fn a_syntax_error_publishes_and_a_fix_clears_it() {
    let scratch = RuneScratch::new("syntax");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    let broken = RUNE_MAIN.replace("type Trade:", "type Trade");
    let all = open_rune(&mut service, &mut socket, &main, &broken).await;
    let diagnostics = last_for(&all, &main).expect("the open publishes");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.severity == Some(DiagnosticSeverity::ERROR)),
        "{diagnostics:?}"
    );

    let all = change(
        &mut service,
        &mut socket,
        &main,
        2,
        json!([{"text": RUNE_MAIN}]),
    )
    .await;
    assert_eq!(last_for(&all, &main), Some(Vec::new()));
}

#[tokio::test]
async fn an_unknown_type_is_a_resolution_error_on_its_reference() {
    let scratch = RuneScratch::new("unknown");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    let text = RUNE_MAIN.replace("buyer Party", "buyer Missing");
    let all = open_rune(&mut service, &mut socket, &main, &text).await;
    let diagnostics = last_for(&all, &main).expect("the open publishes");
    let error = diagnostics
        .iter()
        .find(|d| d.message.contains("Missing"))
        .unwrap_or_else(|| panic!("an error names the type: {diagnostics:?}"));
    assert_eq!(error.severity, Some(DiagnosticSeverity::ERROR));
    assert_eq!(
        error.range.start.line,
        position(&text, "Missing", 0, 0).line
    );
}

#[tokio::test]
async fn closing_a_document_clears_its_diagnostics() {
    let scratch = RuneScratch::new("close");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    let broken = RUNE_MAIN.replace("buyer Party", "buyer Missing");
    open_rune(&mut service, &mut socket, &main, &broken).await;
    let close = service.ready().await.unwrap().call(
        jsonrpc::Request::build("textDocument/didClose")
            .params(json!({"textDocument": {"uri": main.as_str()}}))
            .finish(),
    );
    let (result, all) = tokio::join!(close, publishes(&mut socket));
    result.unwrap();
    assert_eq!(last_for(&all, &main), Some(Vec::new()));
}

#[tokio::test]
async fn an_edit_to_an_open_sibling_reaches_its_importer() {
    // The importer resolves against the sibling's open buffer, not disk.
    let scratch = RuneScratch::new("sibling");
    let (mut service, mut socket) = initialized_service().await;
    let base = scratch.uri("base.rosetta");
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &base, RUNE_BASE).await;
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    change(
        &mut service,
        &mut socket,
        &base,
        2,
        json!([{"text": RUNE_BASE.replace("type Party:", "type Person:")}]),
    )
    .await;
    // A no-op edit republishes main from the rebuilt snapshot.
    let all = change(
        &mut service,
        &mut socket,
        &main,
        2,
        json!([{"text": RUNE_MAIN}]),
    )
    .await;
    let diagnostics = last_for(&all, &main).expect("main republishes");
    assert!(
        diagnostics.iter().any(|d| d.message.contains("Party")),
        "Party is gone from the open base: {diagnostics:?}"
    );
}

// --- incremental sync ----------------------------------------------------------

#[tokio::test]
async fn ranged_edits_apply_in_order() {
    let scratch = RuneScratch::new("ranged");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    // Rename the reference, then break it, in one batch: the second range
    // is against the text the first left.
    let start = position(RUNE_MAIN, "buyer Party", 0, 6);
    let first = json!({
        "range": {"start": start, "end": {"line": start.line, "character": start.character + 5}},
        "text": "Role",
    });
    let second = json!({
        "range": {"start": start, "end": {"line": start.line, "character": start.character + 4}},
        "text": "Nothing",
    });
    let all = change(&mut service, &mut socket, &main, 2, json!([first, second])).await;
    let text = service.inner().documents.lock().unwrap()[&main]
        .text
        .clone();
    assert_eq!(text, RUNE_MAIN.replace("buyer Party", "buyer Nothing"));
    let diagnostics = last_for(&all, &main).expect("the change publishes");
    assert!(
        diagnostics.iter().any(|d| d.message.contains("Nothing")),
        "{diagnostics:?}"
    );
}

// --- symbols -----------------------------------------------------------------

#[tokio::test]
async fn document_symbols_name_every_declaration_with_its_kind() {
    let scratch = RuneScratch::new("symbols");
    let (mut service, mut socket) = initialized_service().await;
    let base = scratch.uri("base.rosetta");
    open_rune(&mut service, &mut socket, &base, RUNE_BASE).await;
    let symbols = document_symbols(&mut service, &base).await;
    let found: Vec<(String, tower_lsp_server::ls_types::SymbolKind)> = symbols
        .iter()
        .map(|symbol| (symbol.name.clone(), symbol.kind))
        .collect();
    for expected in [
        (
            "demo.base".to_string(),
            tower_lsp_server::ls_types::SymbolKind::NAMESPACE,
        ),
        (
            "demo.base.tagged".to_string(),
            tower_lsp_server::ls_types::SymbolKind::INTERFACE,
        ),
        (
            "demo.base.tagged.note".to_string(),
            tower_lsp_server::ls_types::SymbolKind::FIELD,
        ),
        (
            "demo.base.Party".to_string(),
            tower_lsp_server::ls_types::SymbolKind::STRUCT,
        ),
        (
            "demo.base.Party.name".to_string(),
            tower_lsp_server::ls_types::SymbolKind::FIELD,
        ),
        (
            "demo.base.Role".to_string(),
            tower_lsp_server::ls_types::SymbolKind::ENUM,
        ),
        (
            "demo.base.Role.SELLER".to_string(),
            tower_lsp_server::ls_types::SymbolKind::ENUM_MEMBER,
        ),
    ] {
        assert!(found.contains(&expected), "missing {expected:?}: {found:?}");
    }
    // The selection range is the name.
    let party = symbols
        .iter()
        .find(|symbol| symbol.name == "demo.base.Party")
        .unwrap();
    assert_eq!(
        party.selection_range,
        location(RUNE_BASE, &base, "type Party", 0, 5, 5).range
    );
}

#[tokio::test]
async fn workspace_symbols_match_a_case_insensitive_substring() {
    let scratch = RuneScratch::new("workspace-symbols");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    let value = request(&mut service, "workspace/symbol", json!({"query": "PART"})).await;
    let symbols: Vec<SymbolInformation> = serde_json::from_value(value).expect("symbols");
    let party = symbols
        .iter()
        .find(|symbol| symbol.name == "Party")
        .unwrap_or_else(|| panic!("Party matches: {symbols:?}"));
    assert_eq!(party.container_name.as_deref(), Some("demo.base"));
    assert_eq!(party.kind, tower_lsp_server::ls_types::SymbolKind::STRUCT);
    assert_eq!(
        party.location,
        location(
            RUNE_BASE,
            &scratch.uri("base.rosetta"),
            "type Party",
            0,
            5,
            5
        )
    );
    // Built-ins have no file, so they are never results.
    let value = request(&mut service, "workspace/symbol", json!({"query": "int"})).await;
    let symbols: Vec<SymbolInformation> = serde_json::from_value(value).expect("symbols");
    assert!(
        symbols.iter().all(|symbol| symbol.name != "int"),
        "{symbols:?}"
    );
}

// --- hover -------------------------------------------------------------------

#[tokio::test]
async fn hover_shows_definitions_types_cardinalities_and_display_names() {
    let scratch = RuneScratch::new("hover");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    let base = scratch.uri("base.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    open_rune(&mut service, &mut socket, &base, RUNE_BASE).await;

    // A type reference: the target's kind, name and definition.
    let on_reference = hover(
        &mut service,
        &main,
        position(RUNE_MAIN, "buyer Party", 0, 7),
    )
    .await
    .expect("the reference hovers");
    assert!(
        on_reference.contains("**runeType demo.base.Party**"),
        "{on_reference}"
    );
    assert!(on_reference.contains("A party."), "{on_reference}");

    // An attribute: its resolved type and cardinality.
    let on_attribute = hover(
        &mut service,
        &main,
        position(RUNE_MAIN, "buyer Party", 0, 1),
    )
    .await
    .expect("the attribute hovers");
    assert!(
        on_attribute.contains("type: `demo.base.Party` (1..1)"),
        "{on_attribute}"
    );

    // An enum value: its display name.
    let on_value = hover(&mut service, &base, position(RUNE_BASE, "SELLER", 0, 1))
        .await
        .expect("the value hovers");
    assert!(on_value.contains("display: \"Sells\""), "{on_value}");

    // `extends`: the super type rides along.
    let on_swap = hover(&mut service, &main, position(RUNE_MAIN, "type Swap", 0, 6))
        .await
        .expect("the type hovers");
    assert!(on_swap.contains("extends: `demo.main.Trade`"), "{on_swap}");
}

#[tokio::test]
async fn a_builtin_type_hovers_without_a_location() {
    let scratch = RuneScratch::new("builtin");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    let at = position(RUNE_MAIN, "quantity int", 0, 10);
    let markdown = hover(&mut service, &main, at)
        .await
        .expect("a built-in type hovers");
    assert!(markdown.contains("`com.rosetta.model.int`"), "{markdown}");
    assert!(markdown.contains("built-in"), "{markdown}");
    assert_eq!(definition(&mut service, &main, at).await, None);
}

#[tokio::test]
async fn a_rune_type_hovers_with_the_class_it_lowers_to() {
    // A `.mox` importing the file is in its application: the lowered class
    // links back with `lowersFrom`.
    let scratch = RuneScratch::empty("lowers");
    let rosetta = phero_testkit::fixture("tests/conformance/rune-import/basic.rosetta");
    scratch.write("basic.rosetta", &rosetta);
    scratch.write(
        "basic.mox",
        &phero_testkit::fixture("tests/conformance/rune-import/basic.mox"),
    );
    let (mut service, mut socket) = initialized_service().await;
    let uri = scratch.uri("basic.rosetta");
    open_rune(&mut service, &mut socket, &uri, &rosetta).await;
    let markdown = hover(&mut service, &uri, position(&rosetta, "type Bond", 0, 6))
        .await
        .expect("the type hovers");
    assert!(
        markdown.contains("lowered as `phero.sigil.fixture.Bond`"),
        "{markdown}"
    );
}

// --- references ----------------------------------------------------------------

#[tokio::test]
async fn references_reach_across_the_directory() {
    let scratch = RuneScratch::new("references");
    let (mut service, mut socket) = initialized_service().await;
    let base = scratch.uri("base.rosetta");
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &base, RUNE_BASE).await;
    let at = position(RUNE_BASE, "type Party", 0, 6);
    let mut found = references(&mut service, &base, at, true)
        .await
        .expect("references");
    found.sort_by_key(|location| (location.uri.to_string(), location.range.start));
    let mut expected = vec![
        location(RUNE_BASE, &base, "type Party", 0, 5, 5),
        location(RUNE_MAIN, &main, "buyer Party", 0, 6, 5),
    ];
    expected.sort_by_key(|location| (location.uri.to_string(), location.range.start));
    assert_eq!(found, expected);

    let without = references(&mut service, &base, at, false)
        .await
        .expect("references");
    assert_eq!(
        without,
        vec![location(RUNE_MAIN, &main, "buyer Party", 0, 6, 5)]
    );
}

// --- rename --------------------------------------------------------------------

/// The edits of a rename answer, for one document.
fn edits(answer: &serde_json::Value, uri: &Uri) -> Vec<TextEdit> {
    let edit: WorkspaceEdit = serde_json::from_value(answer.clone()).expect("a workspace edit");
    let mut changes = edit.changes.expect("changes");
    assert_eq!(changes.len(), 1, "a rename stays in its document");
    changes.remove(uri).expect("edits for the document")
}

#[tokio::test]
async fn rename_edits_the_declaration_and_its_uses_in_the_document() {
    let scratch = RuneScratch::new("rename");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    let answer = rename(
        &mut service,
        &main,
        position(RUNE_MAIN, "type Trade", 0, 6),
        "Deal",
    )
    .await
    .expect("the rename succeeds");
    let mut ranges: Vec<Range> = edits(&answer, &main)
        .into_iter()
        .inspect(|edit| assert_eq!(edit.new_text, "Deal"))
        .map(|edit| edit.range)
        .collect();
    ranges.sort_by_key(|range| range.start);
    assert_eq!(
        ranges,
        vec![
            location(RUNE_MAIN, &main, "type Trade", 0, 5, 5).range,
            location(RUNE_MAIN, &main, "extends Trade", 0, 8, 5).range,
        ]
    );
}

#[tokio::test]
async fn renaming_another_files_declaration_is_refused_naming_it() {
    let scratch = RuneScratch::new("rename-foreign");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    let refusal = rename(
        &mut service,
        &main,
        position(RUNE_MAIN, "buyer Party", 0, 7),
        "Person",
    )
    .await
    .expect_err("a cross-document rename is refused");
    assert!(refusal.contains("base.rosetta"), "{refusal}");
}

#[tokio::test]
async fn rename_refuses_keywords_invalid_names_members_and_builtins() {
    let scratch = RuneScratch::new("rename-refusals");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;
    let on_trade = position(RUNE_MAIN, "type Trade", 0, 6);
    for name in ["type", "fn", "1x", "^Deal"] {
        assert!(
            rename(&mut service, &main, on_trade, name).await.is_err(),
            "`{name}` is refused"
        );
    }
    // An attribute's uses are not indexed: refused.
    let refusal = rename(
        &mut service,
        &main,
        position(RUNE_MAIN, "buyer Party", 0, 1),
        "purchaser",
    )
    .await
    .expect_err("an attribute rename is refused");
    assert!(refusal.contains("not tracked"), "{refusal}");
    // A built-in has no node: there is nothing to rename.
    let builtin = rename(
        &mut service,
        &main,
        position(RUNE_MAIN, "quantity int", 0, 10),
        "integer",
    )
    .await
    .expect("a built-in rename answers");
    assert!(builtin.is_null(), "{builtin}");
}

#[tokio::test]
async fn rename_replaces_a_caret_escape() {
    let scratch = RuneScratch::empty("rename-caret");
    let text = "namespace demo.caret\nversion \"1.0.0\"\n\ntype ^Leg:\n    n int (1..1)\n\ntype Pair:\n    left ^Leg (1..1)\n";
    scratch.write("caret.rosetta", text);
    let (mut service, mut socket) = initialized_service().await;
    let uri = scratch.uri("caret.rosetta");
    open_rune(&mut service, &mut socket, &uri, text).await;
    let answer = rename(
        &mut service,
        &uri,
        position(text, "type ^Leg", 0, 7),
        "Side",
    )
    .await
    .expect("the rename succeeds");
    let mut ranges: Vec<Range> = edits(&answer, &uri)
        .into_iter()
        .map(|edit| edit.range)
        .collect();
    ranges.sort_by_key(|range| range.start);
    assert_eq!(
        ranges,
        vec![
            location(text, &uri, "type ^Leg", 0, 5, 4).range,
            location(text, &uri, "left ^Leg", 0, 5, 4).range,
        ]
    );
}

// --- completion ----------------------------------------------------------------

#[tokio::test]
async fn completion_follows_the_cursor_context() {
    let scratch = RuneScratch::new("completion");
    let (mut service, mut socket) = initialized_service().await;
    let main = scratch.uri("main.rosetta");
    open_rune(&mut service, &mut socket, &main, RUNE_MAIN).await;

    // A type position: the visible types, imported and built-in.
    let typing = RUNE_MAIN.replace("    leg string (0..*)", "    leg Pa");
    change(
        &mut service,
        &mut socket,
        &main,
        2,
        json!([{"text": typing}]),
    )
    .await;
    let labels = completion_labels(&mut service, &main, after(&typing, "leg Pa", 0)).await;
    assert_eq!(labels, vec!["Party".to_string()]);

    // Inside `[`: annotation names; after the name: its attributes.
    let typing = RUNE_MAIN.replace("    leg string (0..*)", "    leg string (0..*) [");
    change(
        &mut service,
        &mut socket,
        &main,
        3,
        json!([{"text": typing}]),
    )
    .await;
    let labels = completion_labels(&mut service, &main, after(&typing, "(0..*) [", 0)).await;
    assert!(labels.contains(&"tagged".to_string()), "{labels:?}");
    let typing = RUNE_MAIN.replace("    leg string (0..*)", "    leg string (0..*) [tagged ");
    change(
        &mut service,
        &mut socket,
        &main,
        4,
        json!([{"text": typing}]),
    )
    .await;
    let labels = completion_labels(&mut service, &main, after(&typing, "(0..*) [tagged ", 0)).await;
    assert_eq!(labels, vec!["note".to_string()]);

    // Top level: element keywords, filtered by the word typed. The cursor
    // follows `import`, so no type body encloses it (an unindented line
    // inside a type's body still belongs to that body).
    let typing = RUNE_MAIN.replace("import demo.base.*\n", "import demo.base.*\nty\n");
    change(
        &mut service,
        &mut socket,
        &main,
        5,
        json!([{"text": typing}]),
    )
    .await;
    let end = PositionMap::new(&typing).position_for(typing.find("*\nty").unwrap() + 4);
    let labels = completion_labels(&mut service, &main, end).await;
    assert_eq!(labels, vec!["type".to_string(), "typeAlias".to_string()]);
}

#[tokio::test]
async fn an_enum_value_completes_display_name() {
    let scratch = RuneScratch::new("completion-enum");
    let (mut service, mut socket) = initialized_service().await;
    let base = scratch.uri("base.rosetta");
    let typing = RUNE_BASE.replace("    BUYER <\"Buys.\">", "    BUYER ");
    open_rune(&mut service, &mut socket, &base, &typing).await;
    let labels = completion_labels(&mut service, &base, after(&typing, "    BUYER ", 0)).await;
    assert_eq!(labels, vec!["displayName".to_string()]);
}

#[tokio::test]
async fn other_surfaces_ignore_the_rune_trigger_characters() {
    let scratch = RuneScratch::empty("trigger");
    scratch.write("shelf.mox", FIXED);
    let (mut service, mut socket) = initialized_service().await;
    let uri = scratch.uri("shelf.mox");
    open_rune(&mut service, &mut socket, &uri, FIXED).await;
    let value = request(
        &mut service,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": uri.as_str()},
            "position": {"line": 0, "character": 0},
            "context": {"triggerKind": 2, "triggerCharacter": " "},
        }),
    )
    .await;
    assert!(value.is_null(), "{value}");
}

// --- positions -----------------------------------------------------------------

/// The `semanticTokens/full` data of one document.
async fn semantic_data(service: &mut LspService<PheroBackend>, uri: &Uri) -> Vec<u32> {
    let value = request(
        service,
        "textDocument/semanticTokens/full",
        json!({"textDocument": {"uri": uri.as_str()}}),
    )
    .await;
    serde_json::from_value::<SemanticTokens>(value)
        .expect("semantic tokens")
        .data
        .into_iter()
        .flat_map(|token| [token.delta_line, token.delta_start, token.length])
        .collect()
}

#[tokio::test]
async fn positions_count_the_negotiated_encoding() {
    let text = "namespace demo.enc\nversion \"1.0.0\"\n\ntype T: <\"é𐐷\">\n    x int (1..1)\n";
    let scratch = RuneScratch::empty("encoding");
    scratch.write("enc.rosetta", text);
    let uri = scratch.uri("enc.rosetta");

    let (mut utf8, mut socket8, _) =
        initialized_service_with(json!({"general": {"positionEncodings": ["utf-8"]}})).await;
    open_rune(&mut utf8, &mut socket8, &uri, text).await;
    let (mut utf16, mut socket16) = initialized_service().await;
    open_rune(&mut utf16, &mut socket16, &uri, text).await;

    // The definition string holds a two-byte and a four-byte character:
    // its token is 8 bytes long but 5 UTF-16 units.
    let bytes = semantic_data(&mut utf8, &uri).await;
    let units = semantic_data(&mut utf16, &uri).await;
    assert_ne!(bytes, units);
    assert!(bytes.chunks(3).any(|token| token[2] == 8), "{bytes:?}");
    assert!(units.chunks(3).any(|token| token[2] == 5), "{units:?}");
}

/// Random ranged edits (multi-byte text included) keep the server's buffer
/// equal to a mirror, in both encodings (sigil-lsp's `sync_prop`).
#[test]
fn random_ranged_edits_keep_the_buffer_in_sync() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let alphabet = prop_oneof![Just('a'), Just(' '), Just('\n'), Just('é'), Just('𐐷')];
    let text = proptest::collection::vec(alphabet.clone(), 0..12)
        .prop_map(|chars| chars.into_iter().collect::<String>());
    let edit = (0usize..20, 0usize..6, text.clone());
    let cases = (text, proptest::collection::vec(edit, 1..5), any::<bool>());
    let mut runner = TestRunner::new(Config {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|cases| cases.parse().ok())
            .unwrap_or(24),
        ..Config::default()
    });
    runner
        .run(&cases, |(initial, edits, utf8)| {
            runtime.block_on(async {
                let scratch = RuneScratch::empty("sync");
                let uri = scratch.uri("sync.rosetta");
                let capabilities = if utf8 {
                    json!({"general": {"positionEncodings": ["utf-8"]}})
                } else {
                    json!({})
                };
                let (mut service, mut socket, _) = initialized_service_with(capabilities).await;
                open_rune(&mut service, &mut socket, &uri, &initial).await;
                let encoding = if utf8 {
                    crate::position::PositionEncoding::Utf8
                } else {
                    crate::position::PositionEncoding::Utf16
                };
                let mut mirror = initial.clone();
                let mut changes = Vec::new();
                for (start, length, insert) in edits {
                    let boundaries: Vec<usize> = mirror
                        .char_indices()
                        .map(|(index, _)| index)
                        .chain([mirror.len()])
                        .collect();
                    let from = boundaries[start % boundaries.len()];
                    let to = boundaries[(start + length).min(boundaries.len() - 1)].max(from);
                    let map = crate::position::PositionMap::with_encoding(&mirror, encoding);
                    changes.push(json!({
                        "range": map.range_for(phero_driver::Span::from(from..to)),
                        "text": insert,
                    }));
                    mirror.replace_range(from..to, &insert);
                }
                let request = service.ready().await.unwrap().call(
                    jsonrpc::Request::build("textDocument/didChange")
                        .params(json!({
                            "textDocument": {"uri": uri.as_str(), "version": 2},
                            "contentChanges": changes,
                        }))
                        .finish(),
                );
                let drain = drain_socket(&mut socket);
                let (result, ()) = tokio::join!(request, drain);
                result.unwrap();
                let server = service.inner().documents.lock().unwrap()[&uri].text.clone();
                prop_assert_eq!(server, mirror);
                Ok(())
            })
        })
        .unwrap();
}
