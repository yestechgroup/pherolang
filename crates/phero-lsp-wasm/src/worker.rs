//! The wasm32 worker: [`Studio`] and its synchronous message loop.

use std::future::Future;
use std::path::Path;
use std::pin::{pin, Pin};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use futures::Stream;
use phero_driver::host_fs::MemoryFs;
use phero_lsp::PheroBackend;
use tower_lsp_server::jsonrpc::Request;
use tower_lsp_server::{ClientSocket, LspService};
use tower_service::Service;
use wasm_bindgen::prelude::*;

/// Polls without progress allowed before `handle` gives up. Every pending
/// poll is the server waiting for the socket to be drained, which the next
/// iteration does, so a healthy request needs a handful.
const STALL_LIMIT: usize = 1_000_000;

/// One language-server session over an in-memory workspace.
#[wasm_bindgen]
pub struct Studio {
    service: LspService<PheroBackend>,
    socket: ClientSocket,
}

#[wasm_bindgen]
impl Studio {
    /// Creates a session whose non-document reads (imports, decision
    /// tables, machine files, vocabulary snapshots) resolve against `files`:
    /// a JSON object mapping absolute paths (`/studio/support/support.mox`)
    /// to their text. A document the page opens is addressed by the
    /// matching `file://` URI (`file:///studio/support/support.mox`).
    #[wasm_bindgen(constructor)]
    pub fn new(files: &str) -> Result<Studio, JsError> {
        let files: serde_json::Map<String, serde_json::Value> = serde_json::from_str(files)
            .map_err(|error| JsError::new(&format!("files must be a JSON object: {error}")))?;
        let mut fs = MemoryFs::new();
        for (path, text) in files {
            let serde_json::Value::String(text) = text else {
                return Err(JsError::new(&format!("file {path} is not a string")));
            };
            fs.insert(Path::new(&path), text);
        }
        let (service, socket) =
            phero_lsp::service(move |client| PheroBackend::with_fs(client, Arc::new(fs)));
        Ok(Studio { service, socket })
    }

    /// Handles one JSON-RPC message and returns the JSON array of messages
    /// the server produced for it. A response from the client (the server
    /// sends no requests, so there is none to route) yields `[]`.
    pub fn handle(&mut self, message: &str) -> Result<String, JsError> {
        let value: serde_json::Value = serde_json::from_str(message)
            .map_err(|error| JsError::new(&format!("invalid JSON-RPC message: {error}")))?;
        if value.get("method").is_none() {
            return Ok("[]".to_string());
        }
        let request: Request = serde_json::from_value(value)
            .map_err(|error| JsError::new(&format!("invalid JSON-RPC request: {error}")))?;
        let messages = self.dispatch(request)?;
        Ok(format!("[{}]", messages.join(",")))
    }
}

impl Studio {
    /// Runs one request to completion, collecting what the server emits.
    fn dispatch(&mut self, request: Request) -> Result<Vec<String>, JsError> {
        let mut context = Context::from_waker(Waker::noop());
        let mut out = Vec::new();

        // The service is always ready until `exit`; after it, every call is
        // refused, which is the LSP contract.
        if let Poll::Ready(Err(_)) = self.service.poll_ready(&mut context) {
            return Err(JsError::new("the language server has exited"));
        }
        let mut call = pin!(self.service.call(request));
        let mut socket = Pin::new(&mut self.socket);
        let mut stalls = 0;
        let response = loop {
            drain(socket.as_mut(), &mut context, &mut out)?;
            match call.as_mut().poll(&mut context) {
                Poll::Ready(response) => break response,
                Poll::Pending => {
                    stalls += 1;
                    if stalls > STALL_LIMIT {
                        return Err(JsError::new("the language server stalled"));
                    }
                }
            }
        };
        drain(socket, &mut context, &mut out)?;
        match response {
            Ok(Some(response)) => out.push(to_json(&response)?),
            Ok(None) => {}
            Err(_) => return Err(JsError::new("the language server has exited")),
        }
        Ok(out)
    }
}

/// Takes every message the server has queued on its socket.
fn drain(
    mut socket: Pin<&mut ClientSocket>,
    context: &mut Context<'_>,
    out: &mut Vec<String>,
) -> Result<(), JsError> {
    while let Poll::Ready(Some(message)) = socket.as_mut().poll_next(context) {
        out.push(to_json(&message)?);
    }
    Ok(())
}

fn to_json(value: &impl serde::Serialize) -> Result<String, JsError> {
    serde_json::to_string(value).map_err(|error| JsError::new(&error.to_string()))
}
