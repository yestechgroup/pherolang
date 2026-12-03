//! LSP server tests: the Studio panels' custom requests (ADR 0015, ST6 —
//! pherolang#492), `phero/impact` and `phero/generated`, over a scratch
//! copy of `examples/support` with every file open, the way Studio runs.
//!
//! Impact is the `affected-by` envelope of the node under the cursor;
//! generated is the pure backends' output for one class. Both must follow
//! the open buffers, not the disk.

use super::republish::{change_file, open_file, surface_names, with_publishes, Scratch};
use super::*;

use serde_json::{json, Value};
use tower::{Service, ServiceExt};
use tower_lsp_server::jsonrpc;
use tower_lsp_server::LspService;

/// Sends one custom request and returns its result.
async fn request(
    service: &mut LspService<PheroBackend>,
    socket: &mut tower_lsp_server::ClientSocket,
    method: &'static str,
    params: Value,
) -> Value {
    let call = service.ready().await.unwrap().call(
        jsonrpc::Request::build(method)
            .id(7)
            .params(params)
            .finish(),
    );
    let (response, _, _) = with_publishes(socket, call).await;
    let response = response.unwrap().expect("a response");
    assert!(response.is_ok(), "{method} failed: {response:?}");
    response.result().cloned().unwrap_or(Value::Null)
}

/// A service with every file of the example open.
async fn studio(
    tag: &str,
) -> (
    Scratch,
    LspService<PheroBackend>,
    tower_lsp_server::ClientSocket,
) {
    let scratch = Scratch::new(tag);
    let (mut service, mut socket) =
        initialized_service_on(Arc::new(phero_driver::host_fs::DiskFs)).await;
    for name in surface_names(&scratch) {
        open_file(&mut service, &mut socket, &scratch, &name).await;
    }
    (scratch, service, socket)
}

/// The position of the `nth` `needle` in a scratch file, shifted `by`.
fn at(scratch: &Scratch, name: &str, needle: &str, by: u32) -> Value {
    let (line, character) = pos_of(&scratch.text(name), needle, 0);
    json!({ "line": line, "character": character + by })
}

fn result_ids(impact: &Value) -> Vec<String> {
    impact["envelope"]["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(|hit| hit["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn impact_is_the_affected_by_closure_of_the_node_under_the_cursor() {
    let (scratch, mut service, mut socket) = studio("impact").await;
    let domain = scratch.uri("support.mox");
    let impact = request(
        &mut service,
        &mut socket,
        crate::studio::IMPACT,
        json!({
            "textDocument": {"uri": domain.as_str()},
            "position": at(&scratch, "support.mox", "class Ticket", 6),
        }),
    )
    .await;
    let ticket = "class:support.mox#nz.example.support.Ticket";
    assert_eq!(impact["envelope"]["query"], "affectedBy");
    assert_eq!(impact["envelope"]["resolved"], ticket);
    let ids = result_ids(&impact);
    assert_eq!(
        ids.first().map(String::as_str),
        Some(ticket),
        "depth 0 is the subject"
    );
    let capability = "capability:support.actor#Support.ResolveTicket";
    assert!(
        ids.iter().any(|id| id == capability),
        "the policy's capability on Ticket is affected: {ids:#?}"
    );
    assert!(
        ids.iter().any(|id| id.contains("support.ddd#")),
        "the design over Ticket is affected: {ids:#?}"
    );
    // Every result names a node; the ones the span tables cover land.
    let location = &impact["locations"][capability];
    assert_eq!(location["uri"], scratch.uri("support.actor").as_str());

    // The panel follows the open buffer: drop the capability and it is no
    // longer in the closure.
    let policy = scratch.uri("support.actor");
    let edited = scratch
        .text("support.actor")
        .replace("    capability ResolveTicket on Ticket\n", "")
        .replace("        permit ResolveTicket\n", "")
        .replace("        forbid ResolveTicket\n", "");
    change_file(&mut service, &mut socket, &policy, 2, &edited).await;
    let impact = request(
        &mut service,
        &mut socket,
        crate::studio::IMPACT,
        json!({
            "textDocument": {"uri": domain.as_str()},
            "position": at(&scratch, "support.mox", "class Ticket", 6),
        }),
    )
    .await;
    assert!(!result_ids(&impact).iter().any(|id| id == capability));
}

#[tokio::test]
async fn impact_is_null_where_the_cursor_names_nothing() {
    let (scratch, mut service, mut socket) = studio("impact-none").await;
    let impact = request(
        &mut service,
        &mut socket,
        crate::studio::IMPACT,
        json!({
            "textDocument": {"uri": scratch.uri("support.mox").as_str()},
            "position": {"line": 0, "character": 0},
        }),
    )
    .await;
    assert_eq!(impact, Value::Null);
}

fn outputs_of(generated: &Value) -> Vec<(String, String, String, Option<String>)> {
    generated["outputs"]
        .as_array()
        .expect("outputs")
        .iter()
        .map(|output| {
            (
                output["backend"].as_str().unwrap().to_string(),
                output["file"].as_str().unwrap().to_string(),
                output["text"].as_str().unwrap().to_string(),
                output["error"].as_str().map(str::to_string),
            )
        })
        .collect()
}

#[tokio::test]
async fn generated_is_the_backends_output_for_the_class() {
    let (scratch, mut service, mut socket) = studio("generated").await;
    let domain = scratch.uri("support.mox");
    // A feature selects its class.
    let generated = request(
        &mut service,
        &mut socket,
        crate::studio::GENERATED,
        json!({
            "textDocument": {"uri": domain.as_str()},
            "position": at(&scratch, "support.mox", "boolean internal", 8),
        }),
    )
    .await;
    assert_eq!(generated["class"], "nz.example.support.Ticket");
    assert_eq!(generated["domain"], domain.as_str());
    let classes: Vec<&str> = generated["classes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|class| class.as_str().unwrap())
        .collect();
    assert!(classes.contains(&"nz.example.support.User"), "{classes:?}");

    let outputs = outputs_of(&generated);
    let backends: Vec<(&str, &str)> = outputs
        .iter()
        .map(|(backend, file, _, _)| (backend.as_str(), file.as_str()))
        .collect();
    assert_eq!(
        backends,
        [
            ("rust", "models.rs"),
            ("jsonSchema", "schema.json"),
            ("cedar", "Support.cedar")
        ]
    );
    for (backend, _, text, error) in &outputs {
        assert_eq!(*error, None, "{backend}");
        assert!(!text.is_empty(), "{backend}");
    }
    let rust = &outputs[0].2;
    assert!(rust.contains("pub struct Ticket {"), "{rust}");
    assert!(rust.contains("impl Ticket {"), "{rust}");
    assert!(!rust.contains("pub struct User"), "{rust}");
    let schema: Value = serde_json::from_str(&outputs[1].2).unwrap();
    let defs: Vec<&String> = schema["$defs"].as_object().unwrap().keys().collect();
    assert_eq!(defs, ["Ticket", "TicketRef"]);
    let cedar = &outputs[2].2;
    assert!(
        cedar.contains("action == Support::Action::\"ResolveTicket\", resource is Support::Ticket")
    );
    assert!(
        cedar.contains("context.performed.contains(\"RaiseRefund\")"),
        "unconstrained resources stay"
    );

    // A class named in the request, over the edited buffer.
    let edited = scratch
        .text("support.mox")
        .replace("boolean internal", "boolean confidential");
    change_file(&mut service, &mut socket, &domain, 2, &edited).await;
    let generated = request(
        &mut service,
        &mut socket,
        crate::studio::GENERATED,
        json!({
            "textDocument": {"uri": domain.as_str()},
            "class": "nz.example.support.Ticket",
        }),
    )
    .await;
    let rust = &outputs_of(&generated)[0].2;
    assert!(rust.contains("pub confidential: bool"), "{rust}");
}

#[tokio::test]
async fn generated_reports_a_domain_that_does_not_compile() {
    let (scratch, mut service, mut socket) = studio("generated-broken").await;
    let domain = scratch.uri("support.mox");
    let edited = scratch
        .text("support.mox")
        .replace("boolean internal", "Nope internal");
    change_file(&mut service, &mut socket, &domain, 2, &edited).await;
    let generated = request(
        &mut service,
        &mut socket,
        crate::studio::GENERATED,
        json!({
            "textDocument": {"uri": domain.as_str()},
            "class": "nz.example.support.Ticket",
        }),
    )
    .await;
    for (backend, _, text, error) in outputs_of(&generated) {
        let error = error.unwrap_or_else(|| panic!("{backend} reports the failure"));
        assert!(error.contains("does not compile"), "{backend}: {error}");
        assert!(text.is_empty(), "{backend}");
    }
}
