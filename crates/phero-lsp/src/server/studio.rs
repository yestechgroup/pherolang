//! The Studio panels' custom requests (ADR 0015, S9; milestone ST6).
//!
//! Two requests beyond the LSP, answered from the facts the toolchain
//! already computes — never a second resolver or a second compiler:
//!
//! - **`phero/impact`** — the node under the cursor (resolved exactly as
//!   hover and go-to resolve it) and its `affected-by` closure, the
//!   [`phero_driver::graph::query::affected_by`] envelope verbatim, plus the
//!   landing location of every node the span tables cover.
//! - **`phero/generated`** — for a domain class (the one under the cursor,
//!   or one named in the request), the output of the pure backends over the
//!   live sources: the class's items of the generated Rust (`models.rs`),
//!   its `$defs` entries of the wire JSON Schema, and the Cedar policies of
//!   every `.actor` policy over the class's domain that name it as resource
//!   (or constrain every resource).
//!
//! Both read open buffers over disk, so the panels follow edits. They are
//! ordinary JSON-RPC requests: any client may send them, and the browser
//! worker routes them like every other message.

use std::path::Path;

use phero_driver::graph::query::{self, ClosureDirection, QueryEnvelope};
use phero_ir::graph::{kinds, GraphNode};
use serde::{Deserialize, Serialize};
use tower_lsp_server::jsonrpc::Result;
use tower_lsp_server::ls_types::{Location, Position, TextDocumentIdentifier, Uri};

use super::graph::{node_at, node_location};
use super::PheroBackend;

/// The `phero/impact` method name.
pub const IMPACT: &str = "phero/impact";
/// The `phero/generated` method name.
pub const GENERATED: &str = "phero/generated";

/// `phero/impact` parameters: the cursor.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactParams {
    /// The document the cursor is in.
    pub text_document: TextDocumentIdentifier,
    /// The cursor.
    pub position: Position,
}

/// `phero/impact` result: the `affected-by` envelope of the node under the
/// cursor, and where each node it names lands.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Impact {
    /// The query envelope, exactly as `pherolang graph query affected-by`
    /// writes it (its `resolved` is the node under the cursor).
    pub envelope: QueryEnvelope,
    /// The landing location of each node in `envelope.results`, keyed by
    /// node id. A node the span tables do not cover has no entry.
    pub locations: std::collections::BTreeMap<String, Location>,
}

/// `phero/generated` parameters: a cursor, or a class named in the domain
/// document.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedParams {
    /// The document: the cursor's, or the `.mox` domain `class` names.
    pub text_document: TextDocumentIdentifier,
    /// The cursor; the class is the node under it (a member's class for a
    /// feature or operation). Ignored when `class` is given; with neither,
    /// the document's first class.
    #[serde(default)]
    pub position: Option<Position>,
    /// A class of `text_document`'s domain, by qualified name.
    #[serde(default)]
    pub class: Option<String>,
}

/// `phero/generated` result.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    /// The domain file the class is declared in.
    pub domain: Uri,
    /// The selected class's qualified name.
    pub class: String,
    /// Every class of the domain, by qualified name (the panel's picker).
    pub classes: Vec<String>,
    /// One entry per backend output, in a fixed order: Rust, JSON Schema,
    /// then one per Cedar policy file.
    pub outputs: Vec<GeneratedOutput>,
}

/// One backend's output for the class.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedOutput {
    /// The backend: `rust`, `jsonSchema`, or `cedar`.
    pub backend: String,
    /// The generated file this is an excerpt of (`models.rs`,
    /// `schema.json`, `Support.cedar`).
    pub file: String,
    /// The class's part of the file; empty when the backend failed.
    pub text: String,
    /// Why the backend produced nothing, verbatim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PheroBackend {
    /// `phero/impact`: `None` when the cursor names nothing the graph
    /// models.
    pub async fn impact(&self, params: ImpactParams) -> Result<Option<Impact>> {
        let uri = params.text_document.uri;
        let Some(snapshot) = self.graph_snapshot(&uri) else {
            return Ok(None);
        };
        let index = snapshot.index();
        let Some(node) = node_at(&snapshot, &index, &uri, params.position) else {
            return Ok(None);
        };
        let Ok(envelope) = query::affected_by(&index, &node.id, &[], ClosureDirection::Dependents)
        else {
            return Ok(None);
        };
        let locations = envelope
            .results
            .iter()
            .filter_map(|hit| {
                let node = index.node(&hit.id)?;
                Some((hit.id.clone(), node_location(&snapshot, node)?))
            })
            .collect();
        Ok(Some(Impact {
            envelope,
            locations,
        }))
    }

    /// `phero/generated`: `None` when no domain class is selected.
    pub async fn generated(&self, params: GeneratedParams) -> Result<Option<Generated>> {
        let uri = params.text_document.uri;
        let Some(snapshot) = self.graph_snapshot(&uri) else {
            return Ok(None);
        };
        let index = snapshot.index();
        // A named class is taken as written: a domain that does not compile
        // contributes no graph nodes, and the panel must still say why.
        let (domain, class): (&super::graph::SnapshotFile, String) =
            match (&params.class, params.position) {
                (Some(name), _) => {
                    let Some(file) = snapshot.file_for_uri(&uri) else {
                        return Ok(None);
                    };
                    if !file.display.ends_with(".mox") {
                        return Ok(None);
                    }
                    (file, name.clone())
                }
                (None, Some(position)) => {
                    let Some(node) = node_at(&snapshot, &index, &uri, position) else {
                        return Ok(None);
                    };
                    let Some(class) = owning_class(&index, node) else {
                        return Ok(None);
                    };
                    let Some(domain) = snapshot.file(&class.file) else {
                        return Ok(None);
                    };
                    (domain, class.name.clone())
                }
                // Neither: the panel's first answer for a `.mox` document is
                // its first class.
                (None, None) => {
                    let Some(file) = snapshot.file_for_uri(&uri) else {
                        return Ok(None);
                    };
                    let Some(first) = index
                        .nodes_in_file(&file.display)
                        .iter()
                        .find(|node| node.kind == kinds::CLASS)
                    else {
                        return Ok(None);
                    };
                    (file, first.name.clone())
                }
            };
        let classes: Vec<String> = index
            .nodes_in_file(&domain.display)
            .iter()
            .filter(|node| node.kind == kinds::CLASS)
            .map(|node| node.name.clone())
            .collect();
        let simple = class.rsplit('.').next().unwrap_or(&class);

        let model = self
            .compile_domain(&domain.uri, &domain.text)
            .and_then(|model| {
                if classes.contains(&class) {
                    Ok(model)
                } else {
                    Err(format!("{} declares no class {class}", domain.display))
                }
            });
        let mut outputs = vec![
            output("rust", "models.rs", model.as_ref(), |model| {
                let files = phero_backend_rust::generate(model).map_err(|e| e.to_string())?;
                let text = files
                    .get("models.rs")
                    .map(String::as_str)
                    .unwrap_or_default();
                Ok(rust_items(text, simple))
            }),
            output("jsonSchema", "schema.json", model.as_ref(), |model| {
                let files = phero_backend_jsonschema::generate(
                    model,
                    phero_backend_jsonschema::Profile::Wire,
                )
                .map_err(|e| e.to_string())?;
                let text = files
                    .get("schema.json")
                    .map(String::as_str)
                    .unwrap_or_default();
                schema_defs(text, simple)
            }),
        ];
        outputs.extend(self.cedar_outputs(&snapshot, domain, simple));
        Ok(Some(Generated {
            domain: domain.uri.clone(),
            class,
            classes,
            outputs,
        }))
    }

    /// The domain's lowered model over the live text, or the compile's
    /// first diagnostic.
    fn compile_domain(
        &self,
        uri: &Uri,
        text: &str,
    ) -> std::result::Result<phero_ir::Model, String> {
        let path = uri
            .to_file_path()
            .map(|path| path.into_owned())
            .ok_or_else(|| "the domain is not a file".to_string())?;
        let key = path.display().to_string();
        let imports =
            phero_driver::workspace_imports::collect_for_source_with(self.fs(), &key, &path, text)
                .map_err(|error| error.to_string())?;
        let compilation = phero_driver::compile_str(&key, text, &imports);
        compilation.model.ok_or_else(|| {
            compilation
                .diagnostics
                .first()
                .map(|diagnostic| {
                    format!(
                        "{} does not compile: {}",
                        display_name(&path),
                        diagnostic.message
                    )
                })
                .unwrap_or_else(|| format!("{} does not compile", display_name(&path)))
        })
    }

    /// One Cedar output per `.actor` policy in the snapshot that imports
    /// the domain: the policies naming the class as resource, plus the
    /// ones that constrain every resource.
    fn cedar_outputs(
        &self,
        snapshot: &super::graph::GraphSnapshot,
        domain: &super::graph::SnapshotFile,
        simple: &str,
    ) -> Vec<GeneratedOutput> {
        let Some(domain_path) = domain.uri.to_file_path().map(|path| path.into_owned()) else {
            return Vec::new();
        };
        let domain_key = self
            .fs()
            .canonicalize(&domain_path)
            .unwrap_or_else(|_| domain_path.clone())
            .display()
            .to_string();
        let mut outputs = Vec::new();
        for file in &snapshot.files {
            if !file.display.ends_with(".actor") {
                continue;
            }
            let Some(path) = file.uri.to_file_path().map(|path| path.into_owned()) else {
                continue;
            };
            let surface = super::DocumentSurface::Known(phero_driver::SurfaceKind::Actor);
            let imports = super::graph::resolved_imports(self.fs(), surface, &file.text, &path);
            if !imports.contains(&domain_key) {
                continue;
            }
            let key = path.display().to_string();
            let inputs = self.actor_sources_for(&file.uri, &file.text);
            let compilation = phero_driver::compile_actors_str(&key, &file.text, &inputs);
            let compiled = match (compilation.model, compilation.domains_model) {
                (Some(actors), Some(model)) => Ok((actors, model)),
                _ => Err(compilation
                    .diagnostics
                    .first()
                    .map(|(_, diagnostic)| {
                        format!("{} does not compile: {}", file.display, diagnostic.message)
                    })
                    .unwrap_or_else(|| format!("{} does not compile", file.display))),
            };
            match compiled.and_then(|(actors, model)| {
                phero_backend_cedar::generate(&actors, &model).map_err(|e| e.to_string())
            }) {
                Ok(files) => {
                    for (name, text) in files.iter().filter(|(name, _)| name.ends_with(".cedar")) {
                        outputs.push(GeneratedOutput {
                            backend: "cedar".to_string(),
                            file: name.clone(),
                            text: cedar_policies(text, simple),
                            error: None,
                        });
                    }
                }
                Err(error) => outputs.push(GeneratedOutput {
                    backend: "cedar".to_string(),
                    file: file.display.clone(),
                    text: String::new(),
                    error: Some(error),
                }),
            }
        }
        outputs
    }
}

/// The class a node belongs to: the node itself when it is a class, else
/// the class its `memberOf` edge names (a feature or an operation).
fn owning_class<'a>(
    index: &phero_driver::graph::GraphIndex<'a>,
    node: &'a GraphNode,
) -> Option<&'a GraphNode> {
    if node.kind == kinds::CLASS {
        return Some(node);
    }
    index
        .edges_from(&node.id)
        .iter()
        .filter(|edge| edge.kind == kinds::MEMBER_OF)
        .filter_map(|edge| index.node(&edge.to))
        .find(|owner| owner.kind == kinds::CLASS)
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// One backend output over the compiled domain: the compile error when
/// there is no model, else the backend's own answer.
fn output(
    backend: &str,
    file: &str,
    model: std::result::Result<&phero_ir::Model, &String>,
    generate: impl FnOnce(&phero_ir::Model) -> std::result::Result<String, String>,
) -> GeneratedOutput {
    let result = model.map_err(Clone::clone).and_then(generate);
    let (text, error) = match result {
        Ok(text) => (text, None),
        Err(error) => (String::new(), Some(error)),
    };
    GeneratedOutput {
        backend: backend.to_string(),
        file: file.to_string(),
        text,
        error,
    }
}

/// The top-level items of generated Rust whose subject is `class`: its
/// `struct`, and every `impl` for it, each with its doc comments and
/// attributes. The generator writes items at column 0 and closes each one
/// with a column-0 `}` (or ends it with `;`), which is what the split
/// relies on.
fn rust_items(text: &str, class: &str) -> String {
    let mut items: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines() {
        if current.is_empty() && line.trim().is_empty() {
            continue;
        }
        current.push(line);
        let closes = line == "}" || (!line.starts_with([' ', '\t']) && line.ends_with(';'));
        let only_preamble = current.iter().all(|line| {
            let line = line.trim_start();
            line.starts_with("//") || line.starts_with("#[")
        });
        if closes && !only_preamble {
            if rust_item_subject(&current) == Some(class) {
                items.push(current.join("\n"));
            }
            current.clear();
        }
    }
    items.join("\n\n")
}

/// The type an item declares or implements: `struct X`/`enum X` → `X`,
/// `impl X`/`impl Trait for X` → `X`.
fn rust_item_subject<'a>(item: &[&'a str]) -> Option<&'a str> {
    let header = item.iter().find(|line| {
        let line = line.trim_start();
        !line.starts_with("//") && !line.starts_with("#[")
    })?;
    let header = header.trim_start().trim_start_matches("pub ");
    let rest = if let Some(rest) = header
        .strip_prefix("struct ")
        .or_else(|| header.strip_prefix("enum "))
    {
        rest
    } else {
        let rest = header.strip_prefix("impl")?;
        let rest = rest.trim_start_matches(|c: char| c != ' ').trim_start();
        match rest.split_once(" for ") {
            Some((_, subject)) => subject,
            None => rest,
        }
    };
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The class's `$defs` entries of the wire schema (`X` and its `XRef`),
/// pretty-printed as one object.
fn schema_defs(text: &str, class: &str) -> std::result::Result<String, String> {
    let schema: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("schema.json: {error}"))?;
    let defs = schema
        .get("$defs")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "schema.json has no $defs".to_string())?;
    let mut picked = serde_json::Map::new();
    for name in [class.to_string(), format!("{class}Ref")] {
        if let Some(def) = defs.get(&name) {
            picked.insert(name, def.clone());
        }
    }
    serde_json::to_string_pretty(&serde_json::json!({ "$defs": picked }))
        .map_err(|error| error.to_string())
}

/// The Cedar statements whose resource is `class` (`resource is
/// Ns::Class`) or unconstrained (`resource)`), with their annotations and
/// comments. Statements are the generator's blank-line-separated blocks.
fn cedar_policies(text: &str, class: &str) -> String {
    text.split("\n\n")
        .filter(|block| {
            block.lines().any(|line| {
                let line = line.trim_start();
                (line.starts_with("permit(") || line.starts_with("forbid("))
                    && cedar_resource_matches(line, class)
            })
        })
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Whether a policy head's resource clause is unconstrained (`resource)`)
/// or names `class` (`resource is Ns::Class`).
fn cedar_resource_matches(head: &str, class: &str) -> bool {
    if head.contains(" resource)") {
        return true;
    }
    let Some((_, rest)) = head.split_once("resource is ") else {
        return false;
    };
    let entity = rest.split([')', ',', ' ']).next().unwrap_or_default();
    entity.rsplit("::").next() == Some(class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_items_pick_the_struct_and_its_impls() {
        let text = "/// a\npub struct A {\n    x: i32,\n}\n\nimpl Default for A {\n    fn default() -> Self {\n        Self { x: 0 }\n    }\n}\n\n/// b\n#[derive(Debug)]\npub struct AB {\n}\n\nimpl A {\n\n    pub fn x(&self) {}\n\n}\n\npub type Id = u32;\n";
        assert_eq!(
            rust_items(text, "A"),
            "/// a\npub struct A {\n    x: i32,\n}\n\nimpl Default for A {\n    fn default() -> Self {\n        Self { x: 0 }\n    }\n}\n\nimpl A {\n\n    pub fn x(&self) {}\n\n}"
        );
        assert_eq!(
            rust_items(text, "AB"),
            "/// b\n#[derive(Debug)]\npub struct AB {\n}"
        );
    }

    #[test]
    fn cedar_policies_keep_the_class_and_unconstrained_resources() {
        let text = "// header\n\npermit(principal is S::A, action == S::Action::\"R\", resource is S::Ticket);\n\n@why(\"x\")\nforbid(principal is S::A, action == S::Action::\"R\", resource is S::User);\n\nforbid(principal, action == S::Action::\"R\", resource) when { true };\n";
        assert_eq!(
            cedar_policies(text, "Ticket"),
            "permit(principal is S::A, action == S::Action::\"R\", resource is S::Ticket);\n\nforbid(principal, action == S::Action::\"R\", resource) when { true };"
        );
    }
}
