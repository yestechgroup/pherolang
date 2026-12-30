//! LSP server tests: cross-surface navigation over the semantic graph.
//!
//! One fixture directory per test: the conformance application (one file per
//! surface) copied to a temp directory through the shared `phero-testkit`
//! loader, plus the files the matrix needs that the committed fixture does
//! not carry — an `.ifml` view with `requires:`/`roles:`, and a design whose
//! operation `invokes` a decision service. The `.evt` fixture gains a
//! subscription (subscriptions must name events declared in their own file)
//! and the `.uc` fixture a `realizes` clause.
//!
//! The in-process harness has a capacity-one client socket: every open and
//! change is drained concurrently, the existing `open_at`/`drain_socket`
//! discipline.

use super::*;

use phero_testkit::fixtures;
use serde_json::json;
use std::path::PathBuf;
use tower::{Service, ServiceExt};
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

// --- the fixture -----------------------------------------------------------

/// A design whose operation invokes the fixture's decision service.
const INVOKED_DDD: &str = r#"// The decision-invoking half of the LSP fixture.
import "app.mox";

application Invoked {
    base nz.example.graph
    module assessment {
        service AssessService {
            boolean assess(String ticketNo) invokes GraphDecisions.AssessRefund;
        }
    }
}
"#;

/// An inline `actors` block — the `.mox` surface's own actor/capability
/// nodes, navigated by the `.mox` navigation index.
const INLINE_MOX: &str = r#"package demo.inline

class Doc {
    String title
}

actors Inline {
    actor Reader
    capability ReadDoc on Doc

    grant Reader {
        permit ReadDoc
    }
}
"#;

/// An interaction flow with the authorization clauses (`requires:` names a
/// capability, `roles:` an actor).
const GATE_IFML: &str = r#"// The authorization half of the LSP fixture.
import "app.actor";

view "Gate" {
    requires: [RaiseRefund];
    roles: [Agent];
}
"#;

/// A temp directory holding one fixture instance; removed on drop.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "phero-lsp-graph-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a clock")
                .as_nanos()
        ));
        // The canonical conformance stack (one shared loader, issue
        // pherolang#260), then the LSP-only extras the matrix needs: the
        // unrelated second application (`other.*`), the state-machine pair
        // (its own application), an inline-actors model, and the patched
        // `.evt` (a subscription) / `.uc` (a `realizes` clause) below.
        phero_testkit::copy_fixture_tree(&dir);
        phero_testkit::copy_fixture_files(
            &dir,
            &[
                fixtures::OTHER_MOX,
                fixtures::OTHER_ACTOR,
                fixtures::PAYRUN_MOX,
                fixtures::PAYRUN_DDD,
            ],
        );
        std::fs::write(dir.join("inline.mox"), INLINE_MOX).expect("write inline.mox");
        let evt = dir.join("app.evt");
        let mut text = std::fs::read_to_string(&evt).expect("read app.evt");
        text.push_str(
            "\nsubscription refundDesk {\n    events [ RefundRequested ]\n    consumer refund_approval_service\n}\n",
        );
        std::fs::write(&evt, text).expect("write app.evt");
        let uc = dir.join("app.uc");
        let text = std::fs::read_to_string(&uc).expect("read app.uc");
        let text = text.replace(
            "    first raise then done;\n}",
            "    first raise then done;\n    realizes app.TicketService.raiseRefund;\n}",
        );
        std::fs::write(&uc, text).expect("write app.uc");
        std::fs::write(dir.join("invoked.ddd"), INVOKED_DDD).expect("write invoked.ddd");
        std::fs::write(dir.join("gate.ifml"), GATE_IFML).expect("write gate.ifml");
        Fixture { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(self.path(name)).expect("a file uri")
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name))
            .unwrap_or_else(|error| panic!("read {name}: {error}"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Opens one fixture file, draining the socket concurrently (capacity one).
async fn open_file(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    fixture: &Fixture,
    name: &str,
) {
    let uri = fixture.uri(name);
    let text = fixture.text(name);
    let open = open_at(service, &uri, &text);
    let drain = drain_socket(socket);
    tokio::join!(open, drain);
    drain_socket(socket).await;
}

/// Replaces one open document's text (a `didChange` with a full sync),
/// draining the socket concurrently.
async fn change_file(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    fixture: &Fixture,
    name: &str,
    text: &str,
) {
    let change = service.ready().await.unwrap().call(
        jsonrpc::Request::build("textDocument/didChange")
            .params(json!({
                "textDocument": {"uri": fixture.uri(name).as_str(), "version": 2},
                "contentChanges": [{"text": text}],
            }))
            .finish(),
    );
    let drain = drain_socket(socket);
    tokio::join!(
        async {
            change.await.unwrap();
        },
        drain
    );
    drain_socket(socket).await;
}

// --- request helpers -------------------------------------------------------

/// The position of `needle`'s `nth` occurrence, advanced `into` characters.
pub(super) fn position(text: &str, needle: &str, nth: usize, into: usize) -> Position {
    let (line, character) = pos_of(text, needle, nth);
    Position {
        line,
        character: character + into as u32,
    }
}

/// The location of the name `len` characters long inside `needle`'s `nth`
/// occurrence of `text`.
pub(super) fn location(
    text: &str,
    uri: &Uri,
    needle: &str,
    nth: usize,
    into: usize,
    len: usize,
) -> Location {
    let start = position(text, needle, nth, into);
    Location {
        uri: uri.clone(),
        range: Range {
            start,
            end: Position {
                line: start.line,
                character: start.character + len as u32,
            },
        },
    }
}

pub(super) async fn definition(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
    position: Position,
) -> Option<Location> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/definition")
                .params(json!({
                    "textDocument": {"uri": uri.as_str()},
                    "position": {"line": position.line, "character": position.character},
                }))
                .id(400)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let value = body.expect("gotoDefinition must not error");
    if value.is_null() {
        return None;
    }
    Some(serde_json::from_value(value).expect("a Location"))
}

pub(super) async fn hover(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
    position: Position,
) -> Option<String> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/hover")
                .params(json!({
                    "textDocument": {"uri": uri.as_str()},
                    "position": {"line": position.line, "character": position.character},
                }))
                .id(401)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let value = body.expect("hover must not error");
    if value.is_null() {
        return None;
    }
    let hover: Hover = serde_json::from_value(value).expect("a Hover");
    match hover.contents {
        HoverContents::Markup(markup) => Some(markup.value),
        other => panic!("expected markup contents, got {other:?}"),
    }
}

pub(super) async fn references(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
    position: Position,
    include_declaration: bool,
) -> Option<Vec<Location>> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/references")
                .params(json!({
                    "textDocument": {"uri": uri.as_str()},
                    "position": {"line": position.line, "character": position.character},
                    "context": {"includeDeclaration": include_declaration},
                }))
                .id(402)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let value = body.expect("references must not error");
    if value.is_null() {
        return None;
    }
    Some(serde_json::from_value(value).expect("locations"))
}

/// The rename answer: the workspace edit, or the refusal message.
pub(super) async fn rename(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
    position: Position,
    new_name: &str,
) -> Result<serde_json::Value, String> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/rename")
                .params(json!({
                    "textDocument": {"uri": uri.as_str()},
                    "position": {"line": position.line, "character": position.character},
                    "newName": new_name,
                }))
                .id(403)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    body.map_err(|error| error.message.into_owned())
}

pub(super) async fn document_symbols(
    service: &mut LspService<PheroBackend>,
    uri: &Uri,
) -> Vec<DocumentSymbol> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/documentSymbol")
                .params(json!({"textDocument": {"uri": uri.as_str()}}))
                .id(404)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let value = body.expect("documentSymbol must not error");
    let response: DocumentSymbolResponse =
        serde_json::from_value(value).expect("a DocumentSymbolResponse");
    match response {
        DocumentSymbolResponse::Nested(symbols) => symbols,
        DocumentSymbolResponse::Flat(_) => panic!("expected nested symbols"),
    }
}

/// The file name of a location's URI.
pub(super) fn file_name(location: &Location) -> String {
    location
        .uri
        .path()
        .decode()
        .to_string_lossy()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

// --- the capability matrix: one definition test per row --------------------

#[tokio::test]
async fn actor_capability_class_definition_lands_on_the_mox_name() {
    let fixture = Fixture::new("actor-on-class");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "capability RaiseRefund on Ticket", 0, 27),
    )
    .await
    .expect("the granted class resolves");
    assert_eq!(
        found,
        location(&domain, &fixture.uri("app.mox"), "class Ticket", 0, 6, 6)
    );
}

#[tokio::test]
async fn ddd_capability_definition_lands_on_the_actor_capability() {
    let fixture = Fixture::new("ddd-capability");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "capability RaiseRefund", 0, 11),
    )
    .await
    .expect("the capability clause resolves");
    assert_eq!(
        found,
        location(
            &actor,
            &fixture.uri("app.actor"),
            "capability RaiseRefund",
            0,
            11,
            11
        )
    );
}

#[tokio::test]
async fn ddd_invokes_definition_lands_on_the_dmn_service() {
    let fixture = Fixture::new("ddd-invokes");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "invoked.ddd").await;

    let design = fixture.text("invoked.ddd");
    let decision = fixture.text("app.dmn");
    let found = definition(
        &mut service,
        &fixture.uri("invoked.ddd"),
        position(&design, "invokes GraphDecisions.AssessRefund", 0, 8),
    )
    .await
    .expect("the invoked decision service resolves");
    assert_eq!(
        found,
        location(
            &decision,
            &fixture.uri("app.dmn"),
            "service AssessRefund",
            0,
            8,
            12
        )
    );
}

#[tokio::test]
async fn ddd_emits_definition_lands_on_the_evt_event() {
    let fixture = Fixture::new("ddd-emits");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let events = fixture.text("app.evt");
    let found = definition(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "emits RefundRequested", 0, 6),
    )
    .await
    .expect("the emitted event resolves");
    assert_eq!(
        found,
        location(
            &events,
            &fixture.uri("app.evt"),
            "event RefundRequested",
            0,
            6,
            15
        )
    );
}

#[tokio::test]
async fn evt_consumer_definition_lands_on_the_deploy_component() {
    let fixture = Fixture::new("evt-consumer");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.evt").await;

    let events = fixture.text("app.evt");
    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.evt"),
        position(&events, "consumer refund_approval_service", 0, 9),
    )
    .await
    .expect("the subscription consumer resolves");
    assert_eq!(
        found,
        location(
            &deploy,
            &fixture.uri("app.deploy"),
            "component refund_approval_service",
            0,
            10,
            23
        )
    );
}

#[tokio::test]
async fn ifml_requires_definition_lands_on_the_capability() {
    let fixture = Fixture::new("ifml-requires");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "gate.ifml").await;

    let flow = fixture.text("gate.ifml");
    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("gate.ifml"),
        position(&flow, "requires: [RaiseRefund]", 0, 11),
    )
    .await
    .expect("the required capability resolves");
    assert_eq!(
        found,
        location(
            &actor,
            &fixture.uri("app.actor"),
            "capability RaiseRefund",
            0,
            11,
            11
        )
    );
}

#[tokio::test]
async fn ifml_action_definition_lands_on_the_ddd_operation() {
    let fixture = Fixture::new("ifml-action");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ifml").await;

    let flow = fixture.text("app.ifml");
    let design = fixture.text("app.ddd");
    // `action("RaiseRefund")` binds to the design's `raiseRefund` operation
    // (the #114 case-insensitive rule), so the definition follows `binds`.
    let found = definition(
        &mut service,
        &fixture.uri("app.ifml"),
        position(&flow, "-> action(\"RaiseRefund\")", 0, 11),
    )
    .await
    .expect("the action's bound operation resolves");
    assert_eq!(
        found,
        location(
            &design,
            &fixture.uri("app.ddd"),
            "boolean raiseRefund(",
            0,
            8,
            11
        )
    );
}

#[tokio::test]
async fn deploy_binding_definition_lands_on_the_ddd_module() {
    let fixture = Fixture::new("deploy-binding");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let design = fixture.text("app.ddd");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "design \"app.ddd#desk\"", 0, 9),
    )
    .await
    .expect("the design binding resolves to the module");
    assert_eq!(
        found,
        location(&design, &fixture.uri("app.ddd"), "module desk", 0, 7, 4)
    );
}

#[tokio::test]
async fn uc_realizes_definition_lands_on_the_ddd_operation() {
    let fixture = Fixture::new("uc-realizes");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.uc").await;

    let use_case = fixture.text("app.uc");
    let design = fixture.text("app.ddd");
    let found = definition(
        &mut service,
        &fixture.uri("app.uc"),
        position(
            &use_case,
            "realizes app.TicketService.raiseRefund",
            0,
            "realizes app.".len(),
        ),
    )
    .await
    .expect("the realized operation resolves");
    assert_eq!(
        found,
        location(
            &design,
            &fixture.uri("app.ddd"),
            "boolean raiseRefund(",
            0,
            8,
            11
        )
    );
}

#[tokio::test]
async fn cmmn_execute_definition_lands_on_the_ddd_operation() {
    let fixture = Fixture::new("cmmn-execute");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.cmmn").await;

    let case = fixture.text("app.cmmn");
    let design = fixture.text("app.ddd");
    let found = definition(
        &mut service,
        &fixture.uri("app.cmmn"),
        position(
            &case,
            "execute app.TicketService.raiseRefund",
            0,
            "execute app.".len(),
        ),
    )
    .await
    .expect("the executed operation resolves");
    assert_eq!(
        found,
        location(
            &design,
            &fixture.uri("app.ddd"),
            "boolean raiseRefund(",
            0,
            8,
            11
        )
    );
}

#[tokio::test]
async fn dmn_emits_definition_lands_on_the_evt_event() {
    let fixture = Fixture::new("dmn-emits");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let decision = fixture.text("app.dmn");
    let events = fixture.text("app.evt");
    let found = definition(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&decision, "RefundApproved when", 0, 0),
    )
    .await
    .expect("the emitted event resolves");
    assert_eq!(
        found,
        location(
            &events,
            &fixture.uri("app.evt"),
            "event RefundApproved",
            0,
            6,
            14
        )
    );
}

// --- references, rename, hover, symbols ------------------------------------

#[tokio::test]
async fn references_of_a_capability_span_every_surface() {
    let fixture = Fixture::new("capability-references");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let found = references(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "capability RaiseRefund on Ticket", 0, 11),
        true,
    )
    .await
    .expect("references are served");
    let mut files: Vec<String> = found.iter().map(file_name).collect();
    files.sort();
    assert_eq!(
        files,
        vec!["app.actor", "app.actor", "app.ddd", "app.uc", "gate.ifml"],
        "the declaration, its grant entry, the .ddd clause, the .uc step requirement, and the .ifml requires: {found:?}"
    );
}

#[tokio::test]
async fn rename_from_the_actor_document_edits_only_actor_spans() {
    let fixture = Fixture::new("actor-rename");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let edit = rename(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "capability RaiseRefund on Ticket", 0, 11),
        "RaiseRefundNow",
    )
    .await
    .expect("a declaration-owned rename");
    let changes = edit["changes"].as_object().expect("per-file changes");
    assert_eq!(changes.len(), 1, "one file only: {edit}");
    let edits = changes[fixture.uri("app.actor").as_str()]
        .as_array()
        .expect("edits for the policy");
    assert_eq!(
        edits.len(),
        2,
        "the declaration and the grant entry: {edit}"
    );
    assert!(edits.iter().all(|edit| edit["newText"] == "RaiseRefundNow"));
}

#[tokio::test]
async fn rename_refuses_cross_surface_targets_with_a_message() {
    let fixture = Fixture::new("cross-surface-rename");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let error = rename(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "capability RaiseRefund", 0, 11),
        "RaiseRefundNow",
    )
    .await
    .expect_err("the capability is declared in another document");
    assert!(
        error.contains("app.actor"),
        "the refusal names the owning file: {error}"
    );
    assert!(
        error.contains("RaiseRefund"),
        "the refusal names the symbol: {error}"
    );
}

#[tokio::test]
async fn hover_on_a_capability_names_its_class_and_holders() {
    let fixture = Fixture::new("capability-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let markdown = hover(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "capability RaiseRefund on Ticket", 0, 11),
    )
    .await
    .expect("the capability hovers");
    assert!(
        markdown.contains("capability App.RaiseRefund"),
        "the node's kind and name: {markdown}"
    );
    assert!(
        markdown.contains("nz.example.graph.Ticket"),
        "its granted class: {markdown}"
    );
    assert!(
        markdown.contains("App.Agent"),
        "its grant holders: {markdown}"
    );
    assert!(
        markdown.contains("`.actor` · `app.actor`"),
        "its surface and file: {markdown}"
    );
    assert!(
        markdown.contains("docs/LANGUAGE.md"),
        "its normative docs page: {markdown}"
    );
}

#[tokio::test]
async fn hover_on_a_decision_names_its_kind_and_provenance() {
    let fixture = Fixture::new("decision-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let text = fixture.text("app.dmn");
    let markdown = hover(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&text, "decision RefundEligibility", 0, "decision ".len()),
    )
    .await
    .expect("the decision hovers");
    assert!(
        markdown.contains("decision GraphDecisions.RefundEligibility"),
        "the node's kind and qualified name: {markdown}"
    );
    assert!(
        markdown.contains("`.dmn` · `app.dmn`"),
        "its surface and file: {markdown}"
    );
    assert!(
        markdown.contains("docs/DMN.md"),
        "its normative docs page: {markdown}"
    );
}

#[tokio::test]
async fn hover_on_an_event_names_its_payload() {
    let fixture = Fixture::new("event-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.evt").await;

    let text = fixture.text("app.evt");
    let markdown = hover(
        &mut service,
        &fixture.uri("app.evt"),
        position(&text, "event TicketRaised", 0, "event ".len()),
    )
    .await
    .expect("the event hovers");
    assert!(
        markdown.contains("event app.TicketRaised"),
        "the node's kind and qualified name: {markdown}"
    );
    assert!(markdown.contains("payload"), "its payload: {markdown}");
    assert!(markdown.contains("`state`"), "its typed field: {markdown}");
    assert!(
        markdown.contains("`.evt` · `app.evt`"),
        "its surface and file: {markdown}"
    );
    assert!(
        markdown.contains("docs/EVENTS.md"),
        "its normative docs page: {markdown}"
    );
}

#[tokio::test]
async fn hover_on_a_case_file_item_names_its_case() {
    let fixture = Fixture::new("case-item-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.cmmn").await;

    let text = fixture.text("app.cmmn");
    let markdown = hover(
        &mut service,
        &fixture.uri("app.cmmn"),
        position(&text, "ticket;", 0, 0),
    )
    .await
    .expect("the case-file item hovers");
    assert!(
        markdown.contains("caseFileItem RefundDesk.ticket"),
        "the node's kind and qualified name: {markdown}"
    );
    assert!(
        markdown.contains("`.cmmn` · `app.cmmn`"),
        "its surface and file: {markdown}"
    );
}

/// pherolang#454: a `.ddd` module's `case "<path>";` member navigates to the
/// case the named `.cmmn` file declares, and the case hovers with its owning
/// module (the graph's `owns` edge).
#[tokio::test]
async fn ddd_case_member_definition_lands_on_the_owned_case() {
    let fixture = Fixture::new("case-member");
    let design = fixture.text("app.ddd");
    let design = design.replacen(
        "            capability ReadTicket\n        }\n    }\n}",
        "            capability ReadTicket\n        }\n        case \"app.cmmn\";\n    }\n}",
        1,
    );
    assert!(
        design.contains("case \"app.cmmn\";"),
        "the member was added"
    );
    std::fs::write(fixture.path("app.ddd"), &design).expect("write app.ddd");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let case = fixture.text("app.cmmn");
    let found = definition(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "case \"app.cmmn\"", 0, "case \"".len() + 2),
    )
    .await
    .expect("the owned case resolves");
    assert_eq!(
        found,
        location(
            &case,
            &fixture.uri("app.cmmn"),
            "case RefundDesk",
            0,
            "case ".len(),
            "RefundDesk".len()
        )
    );

    let markdown = hover(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "case \"app.cmmn\"", 0, "case \"".len()),
    )
    .await
    .expect("the member hovers");
    assert!(
        markdown.contains("case RefundDesk"),
        "the member hovers as the case: {markdown}"
    );
    assert!(
        markdown.contains("owned by `GraphDesk.desk`"),
        "the case names its owning module: {markdown}"
    );
}

#[tokio::test]
async fn hover_on_a_use_case_participant_type_resolves_to_its_class() {
    let fixture = Fixture::new("uc-participant-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.uc").await;

    let text = fixture.text("app.uc");
    // `subject Ticket: Ticket { … }`: the type after the colon is the
    // graph reference; the participant's own name is not a node.
    let markdown = hover(
        &mut service,
        &fixture.uri("app.uc"),
        position(&text, "subject Ticket: Ticket", 0, "subject Ticket: ".len()),
    )
    .await
    .expect("the participant's type hovers");
    assert!(
        markdown.contains("class nz.example.graph.Ticket"),
        "the resolved domain class: {markdown}"
    );
    assert!(
        markdown.contains("`.mox` · `app.mox`"),
        "the declaration's surface and file: {markdown}"
    );
}

#[tokio::test]
async fn hover_on_a_view_and_component_names_their_surfaces() {
    let fixture = Fixture::new("ifml-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ifml").await;

    let text = fixture.text("app.ifml");
    let uri = fixture.uri("app.ifml");

    let view = hover(
        &mut service,
        &uri,
        position(&text, "view \"Inbox\"", 0, "view \"".len()),
    )
    .await
    .expect("the view hovers");
    assert!(
        view.contains("view \"Inbox\""),
        "the declaration kind and name: {view}"
    );
    assert!(
        view.contains("`.ifml` · `app.ifml`"),
        "its surface and file: {view}"
    );
    assert!(
        view.contains("docs/IFML.md"),
        "its normative docs page: {view}"
    );

    let component = hover(
        &mut service,
        &uri,
        position(&text, "component \"queue\"", 0, "component \"".len()),
    )
    .await
    .expect("the component hovers");
    assert!(
        component.contains("component") && component.contains("queue"),
        "the component's kind and name: {component}"
    );
    assert!(
        component.contains("`.ifml` · `app.ifml`"),
        "its surface and file: {component}"
    );
}

#[tokio::test]
async fn hover_on_an_ifml_action_names_the_action() {
    let fixture = Fixture::new("ifml-action-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ifml").await;

    let text = fixture.text("app.ifml");
    let markdown = hover(
        &mut service,
        &fixture.uri("app.ifml"),
        position(&text, "action \"RaiseRefund\"", 0, "action \"".len()),
    )
    .await
    .expect("the action hovers");
    assert!(
        markdown.contains("action \"RaiseRefund\""),
        "the declaration kind and name: {markdown}"
    );
    assert!(
        markdown.contains("`.ifml` · `app.ifml`"),
        "its surface and file: {markdown}"
    );
}

#[tokio::test]
async fn hover_on_an_unresolved_reference_is_null() {
    let fixture = Fixture::new("unresolved-hover");
    let text = "application Broken {\n    base demo\n    module desk {\n        service BrokenService {\n            boolean run() capability Missing;\n        }\n    }\n}\n";
    std::fs::write(fixture.path("broken.ddd"), text).expect("write broken.ddd");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "broken.ddd").await;

    assert!(
        hover(
            &mut service,
            &fixture.uri("broken.ddd"),
            position(text, "capability Missing", 0, "capability ".len()),
        )
        .await
        .is_none(),
        "an unresolved capability reference has no hover and no error"
    );
}

#[tokio::test]
async fn document_symbols_match_the_surface_index() {
    let fixture = Fixture::new("ddd-symbols");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let text = fixture.text("app.ddd");
    let symbols = document_symbols(&mut service, &fixture.uri("app.ddd")).await;
    let index = phero_driver::navigation::ddd_index(&text);
    let map = PositionMap::new(&text);
    let expected: Vec<(String, Range)> = index
        .definitions
        .iter()
        .map(|definition| (definition.name.clone(), map.range_for(definition.name_span)))
        .collect();
    let actual: Vec<(String, Range)> = symbols
        .iter()
        .map(|symbol| (symbol.name.clone(), symbol.selection_range))
        .collect();
    assert_eq!(actual, expected);
    assert!(
        symbols
            .iter()
            .any(|symbol| symbol.name.ends_with("TicketService")),
        "the service is part of the outline"
    );
}

// --- snapshot discipline ---------------------------------------------------

#[tokio::test]
async fn graph_snapshot_prefers_open_documents_over_disk() {
    let fixture = Fixture::new("open-wins");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let clause = position(&design, "capability RaiseRefund", 0, 11);
    let design_uri = fixture.uri("app.ddd");

    // The disk text binds the clause to the `.actor` capability.
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;
    assert!(
        definition(&mut service, &design_uri, clause)
            .await
            .is_some(),
        "the disk policy declares the capability"
    );

    // An unsaved edit renames the capability: the open buffer is the truth,
    // so the clause no longer binds anywhere.
    let renamed = fixture
        .text("app.actor")
        .replace("capability RaiseRefund", "capability RaiseRefundGone");
    change_file(&mut service, &mut socket, &fixture, "app.actor", &renamed).await;
    assert!(
        definition(&mut service, &design_uri, clause)
            .await
            .is_none(),
        "the open document's edit removed the capability"
    );
    assert!(
        fixture
            .text("app.actor")
            .contains("capability RaiseRefund on Ticket"),
        "the test never writes the disk copy"
    );
}

#[tokio::test]
async fn non_compiling_sibling_contributes_no_edges() {
    let fixture = Fixture::new("broken-sibling");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let domain = fixture.text("app.mox");
    // A domain reference resolves from the same snapshot.
    assert_eq!(
        definition(
            &mut service,
            &fixture.uri("app.ddd"),
            position(&design, "entity Ticket", 0, 7),
        )
        .await,
        Some(location(
            &domain,
            &fixture.uri("app.mox"),
            "class Ticket",
            0,
            6,
            6
        ))
    );

    // Open the policy as garbage: it contributes no model, so the design's
    // capability clause has nothing to bind to.
    let broken = "actors Support {\n    capability\n";
    let actor_uri = fixture.uri("app.actor");
    let open = open_at(&mut service, &actor_uri, broken);
    let drain = drain_socket(&mut socket);
    tokio::join!(open, drain);
    drain_socket(&mut socket).await;

    assert_eq!(
        definition(
            &mut service,
            &fixture.uri("app.ddd"),
            position(&design, "capability RaiseRefund", 0, 11),
        )
        .await,
        None,
        "a non-compiling sibling contributes no capability node"
    );
}

// --- the remaining matrix rows ---------------------------------------------

#[tokio::test]
async fn actor_grant_entry_definition_lands_on_the_capability() {
    let fixture = Fixture::new("actor-grant");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "permit RaiseRefund", 0, 7),
    )
    .await
    .expect("the grant entry resolves");
    assert_eq!(
        found,
        location(
            &actor,
            &fixture.uri("app.actor"),
            "capability RaiseRefund",
            0,
            11,
            11
        )
    );
}

#[tokio::test]
async fn actor_extends_definition_lands_on_the_parent_actor() {
    let fixture = Fixture::new("actor-extends");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "actor Agent extends Customer", 0, 20),
    )
    .await
    .expect("the parent actor resolves");
    assert_eq!(
        found,
        location(&actor, &fixture.uri("app.actor"), "actor Customer", 0, 6, 8)
    );
}

#[tokio::test]
async fn ddd_injected_repository_definition_lands_on_the_repository() {
    let fixture = Fixture::new("ddd-repository");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let found = definition(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "inject TicketRepository;", 0, 7),
    )
    .await
    .expect("the injected repository resolves");
    assert_eq!(
        found,
        location(
            &design,
            &fixture.uri("app.ddd"),
            "repository TicketRepository",
            0,
            11,
            16
        )
    );
}

#[tokio::test]
async fn ddd_machine_field_definition_lands_on_the_mox_feature() {
    let fixture = Fixture::new("ddd-machine-field");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "payrun.ddd").await;

    let design = fixture.text("payrun.ddd");
    let domain = fixture.text("payrun.mox");
    let found = definition(
        &mut service,
        &fixture.uri("payrun.ddd"),
        position(&design, "machine status: PayRunStatus", 0, 8),
    )
    .await
    .expect("the machine's state field resolves");
    assert_eq!(
        found,
        location(
            &domain,
            &fixture.uri("payrun.mox"),
            "PayRunStatus status",
            0,
            13,
            6
        )
    );
}

#[tokio::test]
async fn ddd_machine_state_enum_definition_lands_on_the_mox_enum() {
    let fixture = Fixture::new("ddd-machine-enum");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "payrun.ddd").await;

    let design = fixture.text("payrun.ddd");
    let domain = fixture.text("payrun.mox");
    let found = definition(
        &mut service,
        &fixture.uri("payrun.ddd"),
        position(&design, "machine status: PayRunStatus", 0, 16),
    )
    .await
    .expect("the machine's state enum resolves");
    assert_eq!(
        found,
        location(
            &domain,
            &fixture.uri("payrun.mox"),
            "enum PayRunStatus",
            0,
            5,
            12
        )
    );
}

#[tokio::test]
async fn evt_field_type_definition_lands_on_the_mox_enum() {
    let fixture = Fixture::new("evt-field-type");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.evt").await;

    let events = fixture.text("app.evt");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.evt"),
        position(&events, "state: TicketState", 0, 7),
    )
    .await
    .expect("the event field's type resolves");
    assert_eq!(
        found,
        location(
            &domain,
            &fixture.uri("app.mox"),
            "enum TicketState",
            0,
            5,
            11
        )
    );
}

#[tokio::test]
async fn ifml_roles_definition_lands_on_the_actor() {
    let fixture = Fixture::new("ifml-roles");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "gate.ifml").await;

    let flow = fixture.text("gate.ifml");
    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("gate.ifml"),
        position(&flow, "roles: [Agent]", 0, 8),
    )
    .await
    .expect("the role resolves");
    assert_eq!(
        found,
        location(&actor, &fixture.uri("app.actor"), "actor Agent", 0, 6, 5)
    );
}

#[tokio::test]
async fn ifml_data_definition_lands_on_the_mox_class() {
    let fixture = Fixture::new("ifml-data");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ifml").await;

    let flow = fixture.text("app.ifml");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.ifml"),
        position(&flow, "data: Ticket;", 0, 6),
    )
    .await
    .expect("the component's data binding resolves");
    assert_eq!(
        found,
        location(&domain, &fixture.uri("app.mox"), "class Ticket", 0, 6, 6)
    );
}

#[tokio::test]
async fn ifml_navigate_definition_lands_on_the_view() {
    let fixture = Fixture::new("ifml-navigate");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ifml").await;

    let flow = fixture.text("app.ifml");
    let found = definition(
        &mut service,
        &fixture.uri("app.ifml"),
        position(&flow, "navigate(\"Intake\"", 0, 10),
    )
    .await
    .expect("the navigation target resolves");
    assert_eq!(
        found,
        // `.ifml` name spans are the quoted string token.
        location(&flow, &fixture.uri("app.ifml"), "view \"Intake\"", 0, 5, 8)
    );
}

#[tokio::test]
async fn deploy_connection_definition_lands_on_the_component() {
    let fixture = Fixture::new("deploy-connection");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "connects web -> api", 0, 16),
    )
    .await
    .expect("the connection endpoint resolves");
    assert_eq!(
        found,
        location(
            &deploy,
            &fixture.uri("app.deploy"),
            "component api: api",
            0,
            10,
            3
        )
    );
}

#[tokio::test]
async fn deploy_without_definition_lands_on_the_component() {
    let fixture = Fixture::new("deploy-without");
    let (mut service, mut socket) = initialized_service().await;
    let edited = fixture.text("app.deploy").replace(
        "    use production_k8s\n",
        "    use production_k8s\n    without refund_approval_service\n",
    );
    std::fs::write(fixture.path("app.deploy"), edited).expect("write app.deploy");
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "without refund_approval_service", 0, 10),
    )
    .await
    .expect("the component left out resolves");
    assert_eq!(
        found,
        location(
            &deploy,
            &fixture.uri("app.deploy"),
            "component refund_approval_service: api",
            0,
            10,
            23
        )
    );
}

#[tokio::test]
async fn uc_policy_actor_definition_lands_on_the_actor() {
    let fixture = Fixture::new("uc-actor");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.uc").await;

    let use_case = fixture.text("app.uc");
    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.uc"),
        position(&use_case, "actor Agent {", 0, 6),
    )
    .await
    .expect("the policy actor resolves");
    assert_eq!(
        found,
        location(&actor, &fixture.uri("app.actor"), "actor Agent", 0, 6, 5)
    );
}

#[tokio::test]
async fn uc_step_requires_definition_lands_on_the_capability() {
    let fixture = Fixture::new("uc-requires");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.uc").await;

    let use_case = fixture.text("app.uc");
    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.uc"),
        position(&use_case, "requires [ RaiseRefund ]", 0, 11),
    )
    .await
    .expect("the step requirement resolves");
    assert_eq!(
        found,
        location(
            &actor,
            &fixture.uri("app.actor"),
            "capability RaiseRefund",
            0,
            11,
            11
        )
    );
}

#[tokio::test]
async fn cmmn_invokes_definition_lands_on_the_decision_service() {
    let fixture = Fixture::new("cmmn-invokes");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.cmmn").await;

    let case = fixture.text("app.cmmn");
    let decision = fixture.text("app.dmn");
    let found = definition(
        &mut service,
        &fixture.uri("app.cmmn"),
        position(&case, "invokes GraphDecisions.AssessRefund", 0, 8),
    )
    .await
    .expect("the invoked decision service resolves");
    assert_eq!(
        found,
        location(
            &decision,
            &fixture.uri("app.dmn"),
            "service AssessRefund",
            0,
            8,
            12
        )
    );
}

#[tokio::test]
async fn cmmn_role_definition_lands_on_the_actor() {
    let fixture = Fixture::new("cmmn-role");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.cmmn").await;

    let case = fixture.text("app.cmmn");
    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.cmmn"),
        position(&case, "role triage as Agent", 0, 15),
    )
    .await
    .expect("the case role's actor resolves");
    assert_eq!(
        found,
        location(&actor, &fixture.uri("app.actor"), "actor Agent", 0, 6, 5)
    );
}

#[tokio::test]
async fn dmn_input_type_definition_lands_on_the_mox_class() {
    let fixture = Fixture::new("dmn-input");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let decision = fixture.text("app.dmn");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&decision, "ticket: Ticket;", 0, 8),
    )
    .await
    .expect("the decision input type resolves");
    assert_eq!(
        found,
        location(&domain, &fixture.uri("app.mox"), "class Ticket", 0, 6, 6)
    );
}

#[tokio::test]
async fn mox_inline_actor_grant_definition_lands_on_the_capability() {
    let fixture = Fixture::new("mox-inline-actors");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "inline.mox").await;

    let source = fixture.text("inline.mox");
    let found = definition(
        &mut service,
        &fixture.uri("inline.mox"),
        position(&source, "permit ReadDoc", 0, 7),
    )
    .await
    .expect("the inline grant entry resolves");
    assert_eq!(
        found,
        location(
            &source,
            &fixture.uri("inline.mox"),
            "capability ReadDoc",
            0,
            11,
            7
        )
    );
}

// --- the definition-matrix rows added by pherolang#256 -----------------------

#[tokio::test]
async fn actor_delegation_from_definition_lands_on_the_actor() {
    let fixture = Fixture::new("actor-delegation-from");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "from Manager", 0, 5),
    )
    .await
    .expect("the delegation's source actor resolves");
    assert_eq!(
        found,
        location(&actor, &fixture.uri("app.actor"), "actor Manager", 0, 6, 7)
    );
}

#[tokio::test]
async fn actor_delegation_to_definition_lands_on_the_agent() {
    let fixture = Fixture::new("actor-delegation-to");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "to AutoTriage", 0, 3),
    )
    .await
    .expect("the delegation's target agent resolves");
    assert_eq!(
        found,
        location(
            &actor,
            &fixture.uri("app.actor"),
            "agent AutoTriage",
            0,
            6,
            10
        )
    );
}

#[tokio::test]
async fn actor_never_both_definition_lands_on_the_capability() {
    let fixture = Fixture::new("actor-never-both");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.actor").await;

    let actor = fixture.text("app.actor");
    let found = definition(
        &mut service,
        &fixture.uri("app.actor"),
        position(&actor, "never_both { ReadTicket", 1, 13),
    )
    .await
    .expect("the never_both name resolves");
    assert_eq!(
        found,
        location(
            &actor,
            &fixture.uri("app.actor"),
            "capability ReadTicket",
            0,
            11,
            10
        )
    );
}

#[tokio::test]
async fn ddd_entity_definition_lands_on_the_mox_class() {
    let fixture = Fixture::new("ddd-entity");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "entity Ticket scaffold", 0, 7),
    )
    .await
    .expect("the designed class resolves");
    assert_eq!(
        found,
        location(&domain, &fixture.uri("app.mox"), "class Ticket", 0, 6, 6)
    );
}

#[tokio::test]
async fn ddd_delegation_forward_definition_lands_on_the_repository_operation() {
    let fixture = Fixture::new("ddd-delegation-forward");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ddd").await;

    let design = fixture.text("app.ddd");
    let found = definition(
        &mut service,
        &fixture.uri("app.ddd"),
        position(&design, "TicketRepository.findById", 0, 0),
    )
    .await
    .expect("the delegated `Repo.op` pair resolves end-to-end");
    assert_eq!(
        found,
        location(&design, &fixture.uri("app.ddd"), "findById;", 1, 0, 8)
    );
}

#[tokio::test]
async fn deploy_flow_binding_has_no_definition_site() {
    let fixture = Fixture::new("deploy-flow");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "flow \"app.ifml\"", 0, 6),
    )
    .await;
    // A flow node's name is the file stem — a host fact with no written
    // declaration site (the `file`-node exclusion), so the binding has no
    // location. The edge still exists (`bindsFlow`).
    assert_eq!(found, None);
}

#[tokio::test]
async fn deploy_requires_definition_lands_on_the_first_mention() {
    let fixture = Fixture::new("deploy-requires");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "requires longRunningProcess", 0, 9),
    )
    .await
    .expect("the required platform capability resolves");
    // A platform capability has no declaration site: the vocabulary is the
    // driver's closed table (pherolang#262), so the editor lands on the first
    // written `requires` mention of the word — a source-backed anchor, never
    // a fabricated declaration.
    assert_eq!(
        found,
        location(
            &deploy,
            &fixture.uri("app.deploy"),
            "requires longRunningProcess",
            0,
            9,
            "longRunningProcess".len()
        )
    );
}

#[tokio::test]
async fn deploy_platform_capability_hover_names_providers_and_holders() {
    let fixture = Fixture::new("deploy-platform-hover");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let markdown = hover(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "requires longRunningProcess", 0, 9),
    )
    .await
    .expect("the platform capability hovers");
    assert!(
        markdown.contains("platformCapability longRunningProcess"),
        "the node's kind and name: {markdown}"
    );
    assert!(
        markdown.contains("standalone") && markdown.contains("kubernetes"),
        "the targets that provide it: {markdown}"
    );
    assert!(
        markdown.contains("GraphDesk.refund_approval_service"),
        "the component that requires it: {markdown}"
    );
}

#[tokio::test]
async fn platform_capability_rename_is_refused() {
    let fixture = Fixture::new("deploy-platform-rename");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let error = rename(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "requires longRunningProcess", 0, 9),
        "sqlDatabase",
    )
    .await
    .expect_err("the platform vocabulary is closed");
    assert!(
        error.contains("platformCapability"),
        "the refusal names the kind: {error}"
    );
    assert!(
        error.contains("longRunningProcess"),
        "the refusal names the symbol: {error}"
    );
    assert!(
        error.contains("vocabulary"),
        "the refusal says why: {error}"
    );
}

#[tokio::test]
async fn deploy_profile_use_definition_lands_on_the_profile() {
    let fixture = Fixture::new("deploy-profile");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "use production_k8s", 0, 4),
    )
    .await
    .expect("the selected profile resolves");
    assert_eq!(
        found,
        location(
            &deploy,
            &fixture.uri("app.deploy"),
            "profile production_k8s",
            0,
            8,
            14
        )
    );
}

#[tokio::test]
async fn deploy_for_definition_lands_on_the_application() {
    let fixture = Fixture::new("deploy-for");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.deploy").await;

    let deploy = fixture.text("app.deploy");
    let found = definition(
        &mut service,
        &fixture.uri("app.deploy"),
        position(&deploy, "deployment production for GraphDesk", 0, 26),
    )
    .await
    .expect("the deployment's application resolves");
    assert_eq!(
        found,
        location(
            &deploy,
            &fixture.uri("app.deploy"),
            "application GraphDesk",
            0,
            12,
            9
        )
    );
}

#[tokio::test]
async fn uc_subject_type_definition_lands_on_the_mox_class() {
    let fixture = Fixture::new("uc-subject-type");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.uc").await;

    let use_case = fixture.text("app.uc");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.uc"),
        position(&use_case, "subject Ticket: Ticket", 0, 16),
    )
    .await
    .expect("the subject's type resolves");
    assert_eq!(
        found,
        location(&domain, &fixture.uri("app.mox"), "class Ticket", 0, 6, 6)
    );
}

#[tokio::test]
async fn uc_message_payload_definition_lands_on_the_evt_event() {
    let fixture = Fixture::new("uc-message-payload");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.uc").await;

    let use_case = fixture.text("app.uc");
    let events = fixture.text("app.evt");
    let found = definition(
        &mut service,
        &fixture.uri("app.uc"),
        position(&use_case, "of RefundRequested", 0, 3),
    )
    .await
    .expect("the message payload resolves");
    assert_eq!(
        found,
        location(
            &events,
            &fixture.uri("app.evt"),
            "event RefundRequested",
            0,
            6,
            15
        )
    );
}

#[tokio::test]
async fn cmmn_case_file_item_type_definition_lands_on_the_mox_class() {
    let fixture = Fixture::new("cmmn-item-type");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.cmmn").await;

    let case = fixture.text("app.cmmn");
    let domain = fixture.text("app.mox");
    let found = definition(
        &mut service,
        &fixture.uri("app.cmmn"),
        position(&case, "Ticket[1..1] ticket", 0, 0),
    )
    .await
    .expect("the case-file item's type resolves");
    assert_eq!(
        found,
        location(&domain, &fixture.uri("app.mox"), "class Ticket", 0, 6, 6)
    );
}

#[tokio::test]
async fn dmn_requirement_information_definition_lands_on_the_decision() {
    let fixture = Fixture::new("dmn-requirement-information");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let decision = fixture.text("app.dmn");
    let found = definition(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&decision, "requires RefundEligibility", 0, 9),
    )
    .await
    .expect("the required decision resolves");
    assert_eq!(
        found,
        location(
            &decision,
            &fixture.uri("app.dmn"),
            "decision RefundEligibility",
            0,
            9,
            17
        )
    );
}

#[tokio::test]
async fn dmn_requirement_knowledge_definition_lands_on_the_bkm() {
    let fixture = Fixture::new("dmn-requirement-knowledge");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let decision = fixture.text("app.dmn");
    let found = definition(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&decision, "invokes assess_refund", 0, 8),
    )
    .await
    .expect("the required knowledge model resolves");
    assert_eq!(
        found,
        location(
            &decision,
            &fixture.uri("app.dmn"),
            "model assess_refund",
            0,
            6,
            13
        )
    );
}

#[tokio::test]
async fn dmn_requirement_authority_definition_lands_on_the_knowledge_source() {
    let fixture = Fixture::new("dmn-requirement-authority");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let decision = fixture.text("app.dmn");
    let found = definition(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&decision, "governed_by RefundPolicy", 0, 12),
    )
    .await
    .expect("the governing knowledge source resolves");
    assert_eq!(
        found,
        location(
            &decision,
            &fixture.uri("app.dmn"),
            "source RefundPolicy",
            0,
            7,
            12
        )
    );
}

#[tokio::test]
async fn dmn_logic_invoke_definition_lands_on_the_bkm() {
    let fixture = Fixture::new("dmn-logic-invoke");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.dmn").await;

    let decision = fixture.text("app.dmn");
    let found = definition(
        &mut service,
        &fixture.uri("app.dmn"),
        position(&decision, "logic invoke assess_refund", 0, 13),
    )
    .await
    .expect("the invoked business knowledge model resolves");
    assert_eq!(
        found,
        location(
            &decision,
            &fixture.uri("app.dmn"),
            "model assess_refund",
            0,
            6,
            13
        )
    );
}

#[tokio::test]
async fn ifml_refresh_definition_lands_on_the_component() {
    let fixture = Fixture::new("ifml-refresh");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "app.ifml").await;

    let flow = fixture.text("app.ifml");
    let found = definition(
        &mut service,
        &fixture.uri("app.ifml"),
        position(&flow, "refresh(\"queue\")", 0, 9),
    )
    .await
    .expect("the refresh target resolves");
    assert_eq!(
        found,
        // `.ifml` name spans are the quoted string token.
        location(
            &flow,
            &fixture.uri("app.ifml"),
            "component \"queue\"",
            0,
            10,
            7
        )
    );
}

// --- `.rosetta` rows (RN15) ---------------------------------------------------

/// Opens `main.rosetta` of a fresh Rune scratch directory; `base.rosetta`
/// stays on disk, in the same pool.
async fn open_rune_main(
    tag: &str,
) -> (
    super::rune::RuneScratch,
    LspService<PheroBackend>,
    tower_lsp_server::ClientSocket,
) {
    let scratch = super::rune::RuneScratch::new(tag);
    let (mut service, mut socket) = initialized_service().await;
    super::rune::open_rune(
        &mut service,
        &mut socket,
        &scratch.uri("main.rosetta"),
        super::rune::RUNE_MAIN,
    )
    .await;
    (scratch, service, socket)
}

#[tokio::test]
async fn rune_attribute_type_definition_lands_on_the_type() {
    use super::rune::{RUNE_BASE, RUNE_MAIN};
    let (scratch, mut service, _socket) = open_rune_main("rune-type").await;
    let found = definition(
        &mut service,
        &scratch.uri("main.rosetta"),
        position(RUNE_MAIN, "buyer Party", 0, 7),
    )
    .await
    .expect("the attribute type resolves");
    assert_eq!(
        found,
        location(
            RUNE_BASE,
            &scratch.uri("base.rosetta"),
            "type Party",
            0,
            5,
            5
        )
    );
}

#[tokio::test]
async fn rune_attribute_type_definition_lands_on_the_enum() {
    use super::rune::{RUNE_BASE, RUNE_MAIN};
    let (scratch, mut service, _socket) = open_rune_main("rune-enum").await;
    let found = definition(
        &mut service,
        &scratch.uri("main.rosetta"),
        position(RUNE_MAIN, "role Role", 0, 6),
    )
    .await
    .expect("the attribute type resolves");
    assert_eq!(
        found,
        location(
            RUNE_BASE,
            &scratch.uri("base.rosetta"),
            "enum Role",
            0,
            5,
            4
        )
    );
}

#[tokio::test]
async fn rune_extends_definition_lands_on_the_super_type() {
    use super::rune::RUNE_MAIN;
    let (scratch, mut service, _socket) = open_rune_main("rune-extends").await;
    let main = scratch.uri("main.rosetta");
    let found = definition(
        &mut service,
        &main,
        position(RUNE_MAIN, "extends Trade", 0, 9),
    )
    .await
    .expect("the super type resolves");
    assert_eq!(found, location(RUNE_MAIN, &main, "type Trade", 0, 5, 5));
}

#[tokio::test]
async fn rune_annotation_definition_lands_on_the_annotation() {
    use super::rune::{RUNE_BASE, RUNE_MAIN};
    let (scratch, mut service, _socket) = open_rune_main("rune-annotation").await;
    let found = definition(
        &mut service,
        &scratch.uri("main.rosetta"),
        position(RUNE_MAIN, "[tagged note]", 0, 2),
    )
    .await
    .expect("the annotation resolves");
    assert_eq!(
        found,
        location(
            RUNE_BASE,
            &scratch.uri("base.rosetta"),
            "annotation tagged",
            0,
            11,
            6
        )
    );
}

#[tokio::test]
async fn rune_builtin_reference_has_no_definition_site() {
    use super::rune::RUNE_MAIN;
    let (scratch, mut service, _socket) = open_rune_main("rune-builtin").await;
    let found = definition(
        &mut service,
        &scratch.uri("main.rosetta"),
        position(RUNE_MAIN, "quantity int", 0, 10),
    )
    .await;
    assert_eq!(found, None, "a built-in type has no file");
}

// --- the matrix self-check ------------------------------------------------

/// Every test the `docs/GRAPH.md` definition-target table names.
///
/// The doc-table test below asserts this list and the table's Test column
/// are the same set, and that every name is still a test function in this
/// file — so renaming a matrix test fails loudly instead of leaving the
/// documentation pointing at a function that no longer exists.
const DEFINITION_MATRIX_TESTS: &[&str] = &[
    "actor_capability_class_definition_lands_on_the_mox_name",
    "actor_grant_entry_definition_lands_on_the_capability",
    "actor_extends_definition_lands_on_the_parent_actor",
    "actor_delegation_from_definition_lands_on_the_actor",
    "actor_delegation_to_definition_lands_on_the_agent",
    "actor_never_both_definition_lands_on_the_capability",
    "ddd_capability_definition_lands_on_the_actor_capability",
    "ddd_invokes_definition_lands_on_the_dmn_service",
    "ddd_emits_definition_lands_on_the_evt_event",
    "ddd_injected_repository_definition_lands_on_the_repository",
    "ddd_entity_definition_lands_on_the_mox_class",
    "ddd_delegation_forward_definition_lands_on_the_repository_operation",
    "ddd_case_member_definition_lands_on_the_owned_case",
    "ddd_machine_field_definition_lands_on_the_mox_feature",
    "ddd_machine_state_enum_definition_lands_on_the_mox_enum",
    "evt_consumer_definition_lands_on_the_deploy_component",
    "evt_field_type_definition_lands_on_the_mox_enum",
    "ifml_requires_definition_lands_on_the_capability",
    "ifml_roles_definition_lands_on_the_actor",
    "ifml_action_definition_lands_on_the_ddd_operation",
    "ifml_data_definition_lands_on_the_mox_class",
    "ifml_navigate_definition_lands_on_the_view",
    "ifml_refresh_definition_lands_on_the_component",
    "deploy_binding_definition_lands_on_the_ddd_module",
    "deploy_connection_definition_lands_on_the_component",
    "deploy_without_definition_lands_on_the_component",
    "deploy_flow_binding_has_no_definition_site",
    "deploy_requires_definition_lands_on_the_first_mention",
    "deploy_profile_use_definition_lands_on_the_profile",
    "deploy_for_definition_lands_on_the_application",
    "uc_realizes_definition_lands_on_the_ddd_operation",
    "uc_subject_type_definition_lands_on_the_mox_class",
    "uc_policy_actor_definition_lands_on_the_actor",
    "uc_step_requires_definition_lands_on_the_capability",
    "uc_message_payload_definition_lands_on_the_evt_event",
    "cmmn_execute_definition_lands_on_the_ddd_operation",
    "cmmn_invokes_definition_lands_on_the_decision_service",
    "cmmn_role_definition_lands_on_the_actor",
    "cmmn_case_file_item_type_definition_lands_on_the_mox_class",
    "dmn_requirement_information_definition_lands_on_the_decision",
    "dmn_requirement_knowledge_definition_lands_on_the_bkm",
    "dmn_requirement_authority_definition_lands_on_the_knowledge_source",
    "dmn_logic_invoke_definition_lands_on_the_bkm",
    "dmn_emits_definition_lands_on_the_evt_event",
    "dmn_input_type_definition_lands_on_the_mox_class",
    "mox_inline_actor_grant_definition_lands_on_the_capability",
    "rune_attribute_type_definition_lands_on_the_type",
    "rune_attribute_type_definition_lands_on_the_enum",
    "rune_extends_definition_lands_on_the_super_type",
    "rune_annotation_definition_lands_on_the_annotation",
    "rune_builtin_reference_has_no_definition_site",
];

/// The `docs/GRAPH.md` definition-target table and this file agree: every
/// row names a test that exists here, and every matrix test is named by a
/// row. The table is the issue's "test" column mapping; this is its gate.
#[test]
fn definition_matrix_names_the_tests_that_cover_it() {
    let doc = phero_testkit::fixture("docs/GRAPH.md");
    let section = doc
        .split("### Definition targets")
        .nth(1)
        .expect("docs/GRAPH.md carries the definition-target section");
    let table = section
        .split("### Rename ownership")
        .next()
        .expect("the section ends at the next heading");

    let mut documented: Vec<&str> = Vec::new();
    for line in table.lines().map(str::trim) {
        if !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        assert_eq!(
            cells.len(),
            4,
            "every definition-target row carries a Test column: {line}"
        );
        if cells[0] == "From (surface)" || cells[0].starts_with("---") {
            continue;
        }
        let names: Vec<&str> = cells[3].split('`').skip(1).step_by(2).collect();
        assert!(
            !names.is_empty(),
            "row '{}' must name at least one test",
            cells[0]
        );
        documented.extend(names);
    }

    let documented: std::collections::BTreeSet<&str> = documented.into_iter().collect();
    let expected: std::collections::BTreeSet<&str> =
        DEFINITION_MATRIX_TESTS.iter().copied().collect();
    assert_eq!(
        documented, expected,
        "the docs/GRAPH.md Test column and DEFINITION_MATRIX_TESTS must name the same tests"
    );

    let source = include_str!("graph.rs");
    for test in DEFINITION_MATRIX_TESTS {
        assert!(
            source.contains(&format!("async fn {test}(")),
            "matrix test `{test}` is named in docs/GRAPH.md but not defined here"
        );
    }
}

// --- DD8: fragment navigation through the merged root ------------------------

/// A minimal design directory for the fragment cases: a root, one fragment,
/// and the domain they share. Unlike [`Fixture`] this copies no conformance
/// tree — the DD8 matrix needs only these three files.
struct FragmentScratch {
    dir: PathBuf,
}

impl FragmentScratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "phero-lsp-fragment-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("a clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create the fragment directory");
        FragmentScratch { dir }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).expect("write a fragment fixture");
    }

    fn uri(&self, name: &str) -> Uri {
        Uri::from_file_path(self.dir.join(name)).expect("a file uri")
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).expect("read a fragment fixture")
    }
}

impl Drop for FragmentScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// DD8 (issue pherolang#305): a reference written in the **root** to a
/// declaration that lives in a **fragment** resolves to the fragment's span.
///
/// The merged artifact attributes every node to the root file, so this
/// exercises all three halves of the wiring at once: the fragment's span
/// index is built with the root application name (an empty index would lose
/// the declaration), the fragment is a participating snapshot file, and the
/// location search falls back from the node's attributed file to the file
/// that spells the declaration.
#[tokio::test]
async fn a_root_reference_to_a_fragment_declaration_lands_in_the_fragment() {
    let scratch = FragmentScratch::new("root-to-fragment");
    scratch.write(
        "demo.mox",
        "package demo\n\nclass Order { String orderNo }\n",
    );
    scratch.write(
        "app.ddd",
        concat!(
            "import \"demo.mox\"\n",
            "import \"sales.ddd\"\n",
            "application Shop {\n",
            "    base demo\n",
            "    module core {\n",
            "        entity Order repository OrderRepository { findById; save; }\n",
            "        service CoreService {\n",
            "            inject OrderRepository;\n",
            "            sell => SalesService.sell;\n",
            "        }\n",
            "    }\n",
            "}\n",
        ),
    );
    scratch.write(
        "sales.ddd",
        concat!(
            "module sales {\n",
            "    service SalesService {\n",
            "        boolean sell(String orderNo);\n",
            "    }\n",
            "}\n",
        ),
    );

    let (mut service, mut socket) = initialized_service().await;
    for name in ["app.ddd", "sales.ddd"] {
        let uri = scratch.uri(name);
        let text = scratch.text(name);
        let open = open_at(&mut service, &uri, &text);
        let drain = drain_socket(&mut socket);
        tokio::join!(open, drain);
        drain_socket(&mut socket).await;
    }

    let root_text = scratch.text("app.ddd");
    let at = position(&root_text, "SalesService.sell", 0, 0);
    let found = definition(&mut service, &scratch.uri("app.ddd"), at).await;
    let fragment_text = scratch.text("sales.ddd");
    // The delegation resolves to the fragment's declared operation; the
    // claim under test is that the location is in the **fragment**, which
    // only the fragment's span table can supply.
    let expected = location(
        &fragment_text,
        &scratch.uri("sales.ddd"),
        "boolean sell",
        0,
        8,
        4,
    );
    assert_eq!(
        found,
        Some(expected),
        "the declaration lives in the fragment, not the root"
    );
}

/// DD8: a reference **inside** a fragment resolves through the merged root —
/// the fragment's own span table is populated with the root's application
/// name, so `inject OrderRepository` in a fragment lands on the root's
/// repository declaration.
#[tokio::test]
async fn a_fragment_reference_resolves_to_a_root_declaration() {
    let scratch = FragmentScratch::new("fragment-to-root");
    scratch.write(
        "demo.mox",
        "package demo\n\nclass Order { String orderNo }\n",
    );
    scratch.write(
        "app.ddd",
        concat!(
            "import \"demo.mox\"\n",
            "import \"sales.ddd\"\n",
            "application Shop {\n",
            "    base demo\n",
            "    module core {\n",
            "        entity Order repository OrderRepository { findById; save; }\n",
            "        service OrderService {\n",
            "            inject OrderRepository;\n",
            "            save => OrderRepository.save;\n",
            "        }\n",
            "    }\n",
            "}\n",
        ),
    );
    scratch.write(
        "sales.ddd",
        concat!(
            "module sales {\n",
            "    service SalesService {\n",
            "        inject OrderService;\n",
            "        save => OrderService.save;\n",
            "    }\n",
            "}\n",
        ),
    );

    let (mut service, mut socket) = initialized_service().await;
    for name in ["app.ddd", "sales.ddd"] {
        let uri = scratch.uri(name);
        let text = scratch.text(name);
        let open = open_at(&mut service, &uri, &text);
        let drain = drain_socket(&mut socket);
        tokio::join!(open, drain);
        drain_socket(&mut socket).await;
    }

    let fragment_text = scratch.text("sales.ddd");
    let at = position(&fragment_text, "save => OrderService.save", 0, 8);
    let found = definition(&mut service, &scratch.uri("sales.ddd"), at).await;
    let root_text = scratch.text("app.ddd");
    // The delegation resolves to the root service's operation; the claim
    // under test is that a reference written in the fragment navigates to a
    // declaration that only the root's file spells.
    let expected = location(
        &root_text,
        &scratch.uri("app.ddd"),
        "save => OrderRepository.save",
        0,
        0,
        4,
    );
    assert_eq!(
        found,
        Some(expected),
        "a fragment's reference resolves through the merged root"
    );
}

/// DD8: the editor's graph snapshot supplies the same fragment file inputs
/// the CLI's `graph build` does — the fragment is a file node and an
/// `applications[].files` member (its declarations are already merged into
/// the root artifact).
#[tokio::test]
async fn the_editor_snapshot_lists_a_roots_fragments_as_application_files() {
    let scratch = FragmentScratch::new("snapshot-files");
    scratch.write(
        "demo.mox",
        "package demo\n\nclass Order { String orderNo }\n",
    );
    scratch.write(
        "app.ddd",
        concat!(
            "import \"demo.mox\"\n",
            "import \"sales.ddd\"\n",
            "application Shop {\n",
            "    base demo\n",
            "    module core {\n",
            "        entity Order repository OrderRepository { findById; }\n",
            "    }\n",
            "}\n",
        ),
    );
    scratch.write(
        "sales.ddd",
        "module sales {\n    service SalesService {\n        boolean sell(String orderNo);\n    }\n}\n",
    );

    let (service, _socket) = initialized_service().await;
    let snapshot = service
        .inner()
        .graph_snapshot(&scratch.uri("app.ddd"))
        .expect("the directory builds a snapshot");
    let application = snapshot
        .model
        .applications
        .iter()
        .find(|application| application.id == "Shop")
        .expect("the authored application id");
    assert!(
        application
            .files
            .iter()
            .any(|file| file.ends_with("sales.ddd")),
        "the fragment is an application file: {:?}",
        application.files
    );
    assert!(
        snapshot
            .model
            .nodes
            .iter()
            .any(|node| node.kind == "file" && node.file.ends_with("sales.ddd")),
        "the fragment owns a file node"
    );
}

// --- data-backed delegations (pherolang#501) -------------------------------

/// The `Leave` domain without its inline actors block, plus an `.actor`
/// file declaring it, so the `via` names resolve across documents.
fn leave_fixture(tag: &str) -> Fixture {
    let fixture = Fixture::new(tag);
    let model = include_str!("../../../../../tests/conformance/models/delegation.mox");
    let domain = &model[..model.find("actors Leave").expect("the actors block")];
    std::fs::write(fixture.path("leave.mox"), domain).expect("write leave.mox");
    let actors = &model[model.find("actors Leave").expect("the actors block")..];
    std::fs::write(
        fixture.path("leave.actor"),
        format!("import \"leave.mox\"\n\n{actors}"),
    )
    .expect("write leave.actor");
    fixture
}

#[tokio::test]
async fn via_record_and_member_of_definitions_land_on_the_mox_classes() {
    let fixture = leave_fixture("via-classes");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "leave.actor").await;
    let actors = fixture.text("leave.actor");
    let domain = fixture.text("leave.mox");
    for (needle, into, class) in [
        ("via AdvisorAccess", "via ".len(), "AdvisorAccess"),
        ("member of AdvisorFirm", "member of ".len(), "AdvisorFirm"),
        ("tenant Organization", "tenant ".len(), "Organization"),
    ] {
        let found = definition(
            &mut service,
            &fixture.uri("leave.actor"),
            position(&actors, needle, 0, into + 1),
        )
        .await
        .unwrap_or_else(|| panic!("`{needle}` resolves"));
        let declaration = format!("class {class} {{");
        assert_eq!(
            found,
            location(
                &domain,
                &fixture.uri("leave.mox"),
                &declaration,
                0,
                "class ".len(),
                class.len()
            ),
            "{needle}"
        );
    }
}

#[tokio::test]
async fn via_feature_definitions_land_on_the_grant_record_features() {
    let fixture = leave_fixture("via-features");
    let (mut service, mut socket) = initialized_service().await;
    open_file(&mut service, &mut socket, &fixture, "leave.actor").await;
    let actors = fixture.text("leave.actor");
    let domain = fixture.text("leave.mox");
    for (needle, into, declaration, feature) in [
        (
            "grantee advisorFirm",
            "grantee ".len(),
            "refers AdvisorFirm[1] advisorFirm",
            "advisorFirm",
        ),
        (
            "grantor clientOrganization",
            "grantor ".len(),
            "refers Organization[1] clientOrganization",
            "clientOrganization",
        ),
        (
            "scope scope",
            "scope ".len(),
            "AdvisoryScope[] scope",
            "scope",
        ),
    ] {
        let found = definition(
            &mut service,
            &fixture.uri("leave.actor"),
            position(&actors, needle, 0, into + 1),
        )
        .await
        .unwrap_or_else(|| panic!("`{needle}` resolves"));
        assert_eq!(
            found,
            location(
                &domain,
                &fixture.uri("leave.mox"),
                declaration,
                0,
                declaration.len() - feature.len(),
                feature.len()
            ),
            "{needle}"
        );
    }
}
