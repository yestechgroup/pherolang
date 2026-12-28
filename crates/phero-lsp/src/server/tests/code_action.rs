//! LSP server tests: code_action.

//! The behavior tests: in-process via `LspService` and a client
//! socket (`tower-lsp` 0.20). The client channel has capacity one —
//! tests must interleave reads (`next_publish`/`drain_socket`) with
//! opens or the server's publish send deadlocks the handler.

use super::*;

use serde_json::json;
use tower::Service;
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

// --- code action (quick fix) ----------------------------------------------

async fn code_actions_at(
    service: &mut LspService<PheroBackend>,
    diagnostics: Vec<Diagnostic>,
    range: Range,
) -> Vec<CodeAction> {
    let response = service
        .call(
            jsonrpc::Request::build("textDocument/codeAction")
                .params(json!({
                    "textDocument": {"uri": uri()},
                    "range": range,
                    "context": {"diagnostics": diagnostics},
                }))
                .id(500)
                .finish(),
        )
        .await
        .unwrap()
        .unwrap();
    let (_, body) = response.into_parts();
    let value = body.expect("codeAction must not error");
    let actions: Vec<CodeActionOrCommand> =
        serde_json::from_value(value).expect("a CodeActionResponse");
    actions
        .into_iter()
        .map(|action| match action {
            CodeActionOrCommand::CodeAction(action) => action,
            CodeActionOrCommand::Command(_) => panic!("expected code actions"),
        })
        .collect()
}

/// The flagship diagnostic as the client would echo it back, plus its
/// published range.
async fn flagship_diagnostic(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
) -> (Diagnostic, Range) {
    open(service, BROKEN).await;
    let publish = next_publish(socket, &uri()).await.expect("publish");
    let diagnostic = publish.diagnostics[0].clone();
    (diagnostic.clone(), diagnostic.range)
}

#[tokio::test]
async fn code_action_at_the_flagship_diagnostic_offers_both_fixes() {
    let (mut service, mut socket) = initialized_service().await;
    let (diagnostic, range) = flagship_diagnostic(&mut service, &mut socket).await;

    let actions = code_actions_at(&mut service, vec![diagnostic.clone()], range).await;
    assert_eq!(actions.len(), 2, "contains and refers fixes");
    assert_eq!(
        actions
            .iter()
            .map(|action| action.title.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Change to `contains Book[..] oops`",
            "Change to `refers Book[..] oops`",
        ]
    );
    for action in &actions {
        assert_eq!(action.kind, Some(CodeActionKind::QUICKFIX));
        assert_eq!(action.diagnostics, Some(vec![diagnostic.clone()]));
    }
    // Each fix inserts its keyword before the offending type `Book` at
    // (4,14).
    let mut edits = actions
        .iter()
        .map(|action| {
            let changes = action.edit.as_ref().unwrap().changes.as_ref().unwrap();
            let edit = &changes.get(&uri()).expect("edits for the uri")[0];
            (edit.new_text.clone(), edit.range)
        })
        .collect::<Vec<_>>();
    edits.sort_by(|a, b| a.0.cmp(&b.0));
    let keyword_range = Range {
        start: Position {
            line: 4,
            character: 14,
        },
        end: Position {
            line: 4,
            character: 14,
        },
    };
    assert_eq!(
        edits,
        vec![
            ("contains ".to_string(), keyword_range),
            ("refers ".to_string(), keyword_range),
        ]
    );
}

#[tokio::test]
async fn code_action_ignores_diagnostics_without_a_matching_code() {
    let (mut service, mut socket) = initialized_service().await;
    let (diagnostic, range) = flagship_diagnostic(&mut service, &mut socket).await;
    let unrelated = Diagnostic {
        code: None,
        ..diagnostic
    };
    let actions = code_actions_at(&mut service, vec![unrelated], range).await;
    assert!(actions.is_empty(), "no fixes for unrelated diagnostics");
}

// --- suggested renames ------------------------------------------------------

/// One example file opened with a misspelled name: the buffer's text and
/// the diagnostics published for it.
struct Misspelled {
    uri: Uri,
    text: String,
    service: LspService<PheroBackend>,
    diagnostics: Vec<Diagnostic>,
}

/// Opens `examples/support/<file>` with the edit `find` → `replace` applied
/// to the buffer only (the tree on disk is never touched).
async fn misspell(file: &str, find: &str, replace: &str) -> Misspelled {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/support")
        .join(file)
        .canonicalize()
        .expect("the example exists");
    let original = std::fs::read_to_string(&path).expect("read the example");
    assert!(original.contains(find), "{file} no longer has `{find}`");
    let text = original.replacen(find, replace, 1);
    let uri = Uri::from_file_path(&path).expect("a file uri");
    let (mut service, mut socket) = initialized_service().await;
    let ((), publish) = tokio::join!(
        open_at(&mut service, &uri, &text),
        next_publish(&mut socket, &uri)
    );
    let diagnostics = publish.expect("diagnostics are published").diagnostics;
    Misspelled {
        uri,
        text,
        service,
        diagnostics,
    }
}

impl Misspelled {
    /// The rename fixes offered over the whole document.
    async fn renames(&mut self) -> Vec<CodeAction> {
        let end = Position::new(u32::MAX, 0);
        let response = self
            .service
            .call(
                jsonrpc::Request::build("textDocument/codeAction")
                    .params(json!({
                        "textDocument": {"uri": self.uri},
                        "range": Range::new(Position::default(), end),
                        "context": {"diagnostics": self.diagnostics},
                    }))
                    .id(501)
                    .finish(),
            )
            .await
            .unwrap()
            .unwrap();
        let body = response.into_parts().1.expect("codeAction must not error");
        let actions: Vec<CodeAction> = serde_json::from_value(body).expect("code actions");
        actions
            .into_iter()
            .filter(|action| action.title.starts_with("Rename to `"))
            .collect()
    }

    /// The document after `action`'s one edit.
    fn apply(&self, action: &CodeAction) -> String {
        let changes = action.edit.as_ref().unwrap().changes.as_ref().unwrap();
        let [edit] = changes[&self.uri].as_slice() else {
            panic!("one edit: {changes:?}");
        };
        // The examples are ASCII, so characters are bytes.
        let offset = |position: Position| {
            let line: usize = self
                .text
                .split_inclusive('\n')
                .take(position.line as usize)
                .map(str::len)
                .sum();
            line + position.character as usize
        };
        let mut text = self.text.clone();
        text.replace_range(
            offset(edit.range.start)..offset(edit.range.end),
            &edit.new_text,
        );
        text
    }
}

/// Misspells a name in a real example on every surface that suggests names
/// and requires the offered fix to restore the file exactly.
async fn round_trips(file: &str, typos: &[(&str, &str)]) {
    let mut failures = Vec::new();
    for (find, replace) in typos {
        let mut opened = misspell(file, find, replace).await;
        let restored = opened.text.replacen(replace, find, 1);
        let renames = opened.renames().await;
        if !renames
            .iter()
            .any(|action| opened.apply(action) == restored)
        {
            failures.push(format!(
                "{file}: `{replace}` for `{find}`: {:#?}",
                opened
                    .diagnostics
                    .iter()
                    .map(|diagnostic| (&diagnostic.message, &diagnostic.data))
                    .collect::<Vec<_>>()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn a_misspelled_mox_name_is_renamed_back() {
    round_trips(
        "support.mox",
        &[
            ("String name", "Strng name"),
            ("TicketState state", "TicketStat state"),
            ("refers User[0..1]", "refers Usr[0..1]"),
            ("opposite assignee", "opposite asignee"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_actor_name_is_renamed_back() {
    round_trips(
        "support.actor",
        &[
            ("extends Customer", "extends Custmer"),
            ("grant Finance", "grant Finence"),
            ("permit ResolveTicket", "permit ResolvTicket"),
            (
                "permit ReadTicket when (!internal)",
                "permit ReadTicket when (!intrnal)",
            ),
            ("obligation audit obligation", "obligation audt obligation"),
            ("on Ticket", "on Tiket"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_evt_name_is_renamed_back() {
    round_trips(
        "support.evt",
        &[
            ("title: String", "title: Strng"),
            ("publishes TicketRaised", "publishes TicketRised"),
            (
                "[ RefundRequested RefundApproved ]",
                "[ RefundRequestd RefundApproved ]",
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_dmn_name_is_renamed_back() {
    round_trips(
        "support.dmn",
        &[
            ("ticket: Ticket", "ticket: Tickt"),
            ("eligible: \"Refund", "eligble: \"Refund"),
            ("invoke assess_refund", "invoke asess_refund"),
            ("RefundApproved when", "RefundAproved when"),
            ("requires ticket", "requires tiket"),
            (
                "RefundEligibility requires helper",
                "RefundEligibilty requires helper",
            ),
            ("invokes assess_refund", "invokes assess_refnd"),
            (
                "governed_by ConsumerGuaranteesAct",
                "governed_by ConsumerGuaranteeAct",
            ),
            ("inputs { ticket helper", "inputs { ticket helpr"),
            (
                "outputs { RefundAssessment }",
                "outputs { RefundAssesment }",
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_uc_name_is_renamed_back() {
    round_trips(
        "support.uc",
        &[
            ("actor Agent\n", "actor Agnt\n"),
            ("Ticket: Ticket", "Ticket: Tickt"),
            ("of Ticket from", "of Tickt from"),
            (
                "from Ticket.clarificationRequested",
                "from Ticket.clarificationRequestd",
            ),
            ("then requestInfo;", "then requestInf;"),
            ("raise: raiseRefund", "raise: raiseRefnd"),
            ("requires [ RaiseRefund ]", "requires [ RaiseRefnd ]"),
            ("realizes support.", "realizes suport."),
            ("TicketService.raiseRefund", "TicketServce.raiseRefund"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_deploy_name_is_renamed_back() {
    round_trips(
        "support.deploy",
        &[
            ("web: frontend", "web: fronted"),
            ("connects web", "connects web2"),
            ("target: kubernetes", "target: kubernets"),
            ("tickets -> kafka", "tickts -> kafka"),
            ("tickets -> kafka", "tickets -> kafak"),
            ("for SupportDesk", "for SuportDesk"),
            ("use production_k8s", "use prodution_k8s"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_ddd_name_is_renamed_back() {
    round_trips(
        "support.ddd",
        &[
            ("inject TicketSearch", "inject TicketSerch"),
            ("Ticket raise(NewTicket", "Ticket raise(NewTiket"),
            ("emits TicketRaised", "emits TicketRised"),
            ("capability RaiseRefund", "capability RaiseRefnd"),
            ("throws NotFound,", "throws NotFond,"),
            ("return ticket.raiseRefund", "return ticket.raiseRefnd"),
            ("TicketRepository.delete", "TicketRepository.delte"),
            ("entity Ticket scaffold", "entity Tickt scaffold"),
            ("invariant refundCents", "invariant refundCent"),
            (
                "            state;\n            refundable",
                "            stat;\n            refundable",
            ),
            ("refundable = refundCents", "refundable = refundCent"),
            ("title boost", "titel boost"),
            ("headline = title", "headline = titel"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_cmmn_name_is_renamed_back() {
    round_trips(
        "support.cmmn",
        &[
            ("triage as Agent", "triage as Agnt"),
            ("requires: RaiseRefund", "requires: RaiseRefnd"),
            ("emits TicketResolved", "emits TicketResolvd"),
            ("ticket.create", "ticket.creat"),
            ("RefundDecision[0..1]", "RefundDecison[0..1]"),
            ("performer: triage", "performer: triag"),
            ("execute support.", "execute suport."),
            ("TicketService.raiseRefund", "TicketService.raiseRefnd"),
            ("inputs { ticket cents", "inputs { tickt cents"),
            ("cents = requested_cents", "cent = requested_cents"),
            (
                "RefundDecisions.AssessRefund",
                "RefundDecisions.AssesRefund",
            ),
            (
                "ReviewTicket.complete when (decision",
                "ReviewTicket.complete when (decison",
            ),
            ("RefundSettled.occur", "RefundSetled.occur"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_misspelled_ifml_name_is_renamed_back() {
    round_trips(
        "support.ifml",
        &[
            ("use \"Inbox\"", "use \"Inbx\""),
            ("messages: tickets", "mesages: tickets"),
            ("data: Ticket", "data: Tickt"),
            ("data: AssessRefund", "data: AssesRefund"),
            ("filter: refundCents", "filter: refundCent"),
            ("navigate(\"Queue\"", "navigate(\"Queu\""),
            ("action(\"RaiseRefund\")", "action(\"RaiseRefnd\")"),
            ("target: Ticket", "target: Tikcet"),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_rename_is_not_offered_once_the_text_moved_on() {
    let mut opened = misspell("support.mox", "String name", "Strng name").await;
    assert_eq!(opened.renames().await.len(), 1);
    // The client still holds the old diagnostic; the document is fixed.
    let fixed = opened.text.replacen("Strng name", "String name", 1);
    let change = opened.service.call(
        jsonrpc::Request::build("textDocument/didChange")
            .params(json!({
                "textDocument": {"uri": opened.uri, "version": 2},
                "contentChanges": [{"text": fixed}],
            }))
            .finish(),
    );
    change.await.unwrap();
    assert!(opened.renames().await.is_empty());
}

#[tokio::test]
async fn an_unrelated_name_gets_no_suggestion() {
    let mut opened = misspell("support.mox", "String name", "Zebra name").await;
    assert!(!opened.diagnostics.is_empty());
    assert!(opened.renames().await.is_empty());
}
