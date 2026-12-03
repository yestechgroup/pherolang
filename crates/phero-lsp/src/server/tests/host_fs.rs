//! The `HostFs` seam (ADR 0015, ST2): a backend built on a `MemoryFs`
//! resolves every non-document file — schema imports, vocabulary
//! snapshots — from memory, never the disk. This is the browser worker's
//! posture, exercised natively.

use std::str::FromStr;
use std::sync::Arc;

use phero_driver::host_fs::MemoryFs;

use super::*;

const SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "TodoItem",
  "type": "object",
  "properties": {
    "title": { "type": "string" }
  }
}"#;

const MODEL: &str = r#"package demo

import schema "todo_item.json" as TodoItem

class Wrapper {
    refers TodoItem item
}
"#;

/// A path no disk has, so a pass proves the read came from memory.
fn memory_uri(name: &str) -> Uri {
    Uri::from_str(&format!("file:///phero-memory-fs/{name}")).unwrap()
}

fn workspace_file(relative: &str) -> Vec<u8> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read(root.join(relative)).expect("fixture exists")
}

#[tokio::test]
async fn a_schema_import_resolves_from_the_memory_fs() {
    let fs = MemoryFs::new().with("/phero-memory-fs/todo_item.json", SCHEMA);
    let (mut service, mut socket) = initialized_service_on(Arc::new(fs)).await;
    let model = memory_uri("model.mox");
    open_at(&mut service, &model, MODEL).await;
    let publish = next_publish(&mut socket, &model).await.expect("publish");
    assert!(publish.diagnostics.is_empty(), "{publish:?}");
}

#[tokio::test]
async fn an_empty_memory_fs_provides_nothing() {
    let (mut service, mut socket) = initialized_service_on(Arc::new(MemoryFs::new())).await;
    let model = memory_uri("model.mox");
    open_at(&mut service, &model, MODEL).await;
    let publish = next_publish(&mut socket, &model).await.expect("publish");
    assert!(
        publish
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("was not provided")),
        "{publish:?}"
    );
}

#[tokio::test]
async fn vocabulary_snapshots_resolve_from_the_memory_fs() {
    // The document compiles under its URI; the snapshots live next to the
    // file in the host's tree (before ST1 the driver read `file:///…/vocab`
    // and missed).
    let snapshot = "iso-4217@2024-01-01.json";
    let fs = MemoryFs::new()
        .with(
            "/phero-memory-fs/model.lock",
            workspace_file("tests/conformance/models/model.lock"),
        )
        .with(
            format!("/phero-memory-fs/vocab/{snapshot}"),
            workspace_file(&format!("tests/conformance/models/vocab/{snapshot}")),
        );
    let text = String::from_utf8(workspace_file("tests/conformance/models/currency.mox")).unwrap();
    let (mut service, mut socket) = initialized_service_on(Arc::new(fs)).await;
    let model = memory_uri("currency.mox");
    open_at(&mut service, &model, &text).await;
    let publish = next_publish(&mut socket, &model).await.expect("publish");
    assert!(publish.diagnostics.is_empty(), "{publish:?}");
}
