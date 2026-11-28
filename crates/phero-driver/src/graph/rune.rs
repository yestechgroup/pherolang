//! `.rosetta` (Rune) emission (RN14): the namespace, its elements, their
//! attributes and enum values, and the `extends` / `typeOf` / `lowersFrom`
//! edges.
//!
//! The input is the file's own entry of its `sigil-model/1` artifact
//! (`phero_driver::rune`), which carries every reference already resolved
//! (`type.resolved`, `superType.resolved`). The graph never re-parses.
//!
//! A `lowersFrom` edge runs from the class, enum or datatype that an
//! `import sigil` lowered in a `.mox` of the same application to the Rune
//! element it came from. The edge points at the source, so `affected-by` on a
//! Rune type reaches the synthetic class and everything that uses it.

use phero_ir::graph::{kinds, GraphEdge};
use serde_json::Value;

use super::{ids, Builder, FileRef};

/// A Rune element as the graph sees it.
struct Element<'a> {
    kind: &'static str,
    model_kind: &'a str,
    name: String,
    value: &'a Value,
}

fn namespace(model: &Value) -> &str {
    model["namespace"].as_str().unwrap_or_default()
}

fn elements(model: &Value) -> Vec<Element<'_>> {
    let namespace = namespace(model);
    model["elements"]
        .as_array()
        .map(|elements| {
            elements
                .iter()
                .filter_map(|value| {
                    let model_kind = value["kind"].as_str()?;
                    let kind = ids::rune_element_kind(model_kind)?;
                    let name = value["name"].as_str()?;
                    Some(Element {
                        kind,
                        model_kind,
                        name: ids::rune_name(namespace, &[name]),
                        value,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The named members of an element: attributes for a type, choice or
/// annotation, values for an enum.
fn members<'a>(element: &Element<'a>) -> Vec<(&'static str, String, &'a Value)> {
    let (field, kind) = if element.kind == kinds::RUNE_ENUM {
        ("values", kinds::RUNE_ENUM_VALUE)
    } else if ids::rune_kind_has_attributes(element.model_kind) {
        ("attributes", kinds::RUNE_ATTRIBUTE)
    } else {
        return Vec::new();
    };
    element.value[field]
        .as_array()
        .map(|members| {
            members
                .iter()
                .filter_map(|member| {
                    let name = member["name"].as_str()?;
                    Some((kind, ids::qualify(&[&element.name, name]), member))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Emits the file node, the namespace, and every element and member.
pub(super) fn nodes(builder: &mut Builder, file: &FileRef, model: &Value) {
    builder.add_node(ids::file_node(&file.display, &file.application));
    let namespace = namespace(model);
    if !namespace.is_empty() {
        builder.add_named(
            kinds::RUNE_NAMESPACE,
            &file.display,
            &file.application,
            namespace,
        );
    }
    for element in elements(model) {
        builder.add_named(
            element.kind,
            &file.display,
            &file.application,
            &element.name,
        );
        for (kind, name, _) in members(&element) {
            builder.add_named(kind, &file.display, &file.application, &name);
        }
    }
}

/// Emits `memberOf`, `extends`, `typeOf` and `lowersFrom`, resolving through
/// the node table only.
pub(super) fn edges(builder: &mut Builder, file: &FileRef, model: &Value) {
    let mut edges: Vec<GraphEdge> = Vec::new();
    {
        let symbols = builder.symbols();
        let application = file.application.as_str();
        let rune_type = |resolved: &str| {
            symbols
                .one(kinds::RUNE_TYPE, resolved, application)
                .or_else(|| symbols.one(kinds::RUNE_ENUM, resolved, application))
        };
        for element in elements(model) {
            let id = ids::node(element.kind, &file.display, &element.name);
            if let Some(resolved) = element.value["superType"]["resolved"].as_str() {
                if let Some(target) = rune_type(resolved) {
                    edges.push(GraphEdge::new(&id, &target.id, kinds::EXTENDS));
                }
            }
            for (kind, name, member) in members(&element) {
                let member_id = ids::node(kind, &file.display, &name);
                edges.push(GraphEdge::new(&member_id, &id, kinds::MEMBER_OF));
                if let Some(resolved) = member["type"]["resolved"].as_str() {
                    if let Some(target) = rune_type(resolved) {
                        edges.push(GraphEdge::new(&member_id, &target.id, kinds::TYPE_OF));
                    }
                }
            }
            // The lowered twin: same qualified name, in a `.mox` of this
            // application.
            if matches!(element.kind, kinds::RUNE_TYPE | kinds::RUNE_ENUM) {
                for synthetic_kind in [kinds::CLASS, kinds::ENUM, kinds::DATATYPE] {
                    if let Some(synthetic) = symbols.one(synthetic_kind, &element.name, application)
                    {
                        edges.push(GraphEdge::new(&synthetic.id, &id, kinds::LOWERS_FROM));
                    }
                }
            }
        }
    }
    for edge in edges {
        builder.add_edge(edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{build, GraphFile, GraphInputs};
    use crate::rune::{compile_rune, RuneSelection};
    use crate::{DomainImports, SigilImports};
    use phero_ir::graph::GraphModel;

    const RUNE: &str = "namespace a\n\ntype Base:\n    x int (1..1)\n\ntype T extends Base:\n    e E (0..1)\n    s string (1..1)\n\nenum E:\n    ONE\n";

    /// The file's own entry of its compiled `sigil-model/1` artifact.
    fn entry(key: &str, pool: &[(String, String)]) -> Value {
        let model = compile_rune(&[key], pool, RuneSelection::Closure)
            .model
            .expect("the pool compiles");
        model["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["name"] == key)
            .cloned()
            .unwrap()
    }

    fn rune_inputs(files: &[(&str, &str)]) -> GraphInputs {
        let pool: Vec<(String, String)> = files
            .iter()
            .map(|(key, text)| (key.to_string(), text.to_string()))
            .collect();
        let mut inputs = GraphInputs::default();
        for (key, _) in files {
            let imports = files
                .iter()
                .filter(|(other, _)| other != key)
                .map(|(other, _)| other.to_string())
                .collect();
            inputs
                .runes
                .push(GraphFile::new(*key, *key, imports, entry(key, &pool)));
        }
        inputs
    }

    fn has_edge(graph: &GraphModel, from: &str, to: &str, kind: &str) -> bool {
        graph
            .edges
            .iter()
            .any(|edge| edge.from == from && edge.to == to && edge.kind == kind)
    }

    #[test]
    fn nodes_and_edges_of_one_file() {
        let graph = build(&rune_inputs(&[("a.rosetta", RUNE)]));
        let id = |kind: &str, name: &str| ids::node(kind, "a.rosetta", name);
        for (kind, name) in [
            (kinds::RUNE_NAMESPACE, "a"),
            (kinds::RUNE_TYPE, "a.Base"),
            (kinds::RUNE_TYPE, "a.T"),
            (kinds::RUNE_ATTRIBUTE, "a.T.e"),
            (kinds::RUNE_ENUM, "a.E"),
            (kinds::RUNE_ENUM_VALUE, "a.E.ONE"),
        ] {
            assert!(
                graph.nodes.iter().any(|node| node.id == id(kind, name)),
                "missing {kind} {name}"
            );
        }
        assert!(has_edge(
            &graph,
            &id(kinds::RUNE_TYPE, "a.T"),
            &id(kinds::RUNE_TYPE, "a.Base"),
            kinds::EXTENDS
        ));
        assert!(has_edge(
            &graph,
            &id(kinds::RUNE_ATTRIBUTE, "a.T.e"),
            &id(kinds::RUNE_ENUM, "a.E"),
            kinds::TYPE_OF
        ));
        assert!(has_edge(
            &graph,
            &id(kinds::RUNE_ENUM_VALUE, "a.E.ONE"),
            &id(kinds::RUNE_ENUM, "a.E"),
            kinds::MEMBER_OF
        ));
        // A builtin (`string`) is never a node, so it has no `typeOf` edge.
        assert!(!graph
            .nodes
            .iter()
            .any(|node| node.name.starts_with("com.rosetta")));
        assert!(!graph
            .edges
            .iter()
            .any(|edge| edge.kind == kinds::TYPE_OF
                && edge.from == id(kinds::RUNE_ATTRIBUTE, "a.T.s")));
    }

    #[test]
    fn a_lowered_class_lowers_from_its_rune_type() {
        let domain = "package p\n\nimport sigil \"a.rosetta\"\n\nclass P {\n    refers a.T[] t\n    a.E e\n}\n";
        let imports = DomainImports {
            sigil: SigilImports::new().provide("p.mox", "a.rosetta", RUNE),
            ..DomainImports::default()
        };
        let compilation = crate::compile_str("p.mox", domain, &imports);
        let model = compilation
            .model
            .unwrap_or_else(|| panic!("{:?}", compilation.diagnostics));
        let mut inputs = rune_inputs(&[("a.rosetta", RUNE)]);
        inputs.domains.push(GraphFile::new(
            "p.mox",
            "p.mox",
            vec!["a.rosetta".to_string()],
            model,
        ));
        let graph = build(&inputs);
        let lowers: Vec<_> = graph
            .edges
            .iter()
            .filter(|edge| edge.kind == kinds::LOWERS_FROM)
            .map(|edge| (edge.from.as_str(), edge.to.as_str()))
            .collect();
        assert!(
            lowers.contains(&(
                ids::node(kinds::CLASS, "p.mox", "a.T").as_str(),
                ids::node(kinds::RUNE_TYPE, "a.rosetta", "a.T").as_str()
            )),
            "{lowers:?}"
        );
        assert!(
            lowers.contains(&(
                ids::node(kinds::ENUM, "p.mox", "a.E").as_str(),
                ids::node(kinds::RUNE_ENUM, "a.rosetta", "a.E").as_str()
            )),
            "{lowers:?}"
        );
    }

    #[test]
    fn an_ambiguous_type_emits_no_edge() {
        // Two files of one application declare `a.Base`: the reference is
        // ambiguous, so `T extends Base` binds to neither.
        let graph = build(&rune_inputs(&[
            ("a.rosetta", RUNE),
            ("b.rosetta", "namespace a\n\ntype Base:\n    y int (1..1)\n"),
        ]));
        assert!(!graph.edges.iter().any(|edge| edge.kind == kinds::EXTENDS));
    }
}
