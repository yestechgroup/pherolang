//! `.rosetta` (Rune) emission (RN14): the namespace, its elements, their
//! attributes and enum values, and the `extends` / `typeOf` / `lowersFrom`
//! edges.
//!
//! The input is the file's own entry of its Rune model artifact
//! ([`phero_ir::rune::RuneFile`], `phero_driver::rune`), which carries every
//! reference already resolved (`type.resolved`, `superType.resolved`). The
//! graph never re-parses.
//!
//! A `lowersFrom` edge runs from the class, enum or datatype that an
//! `import rune` lowered in a `.mox` of the same application to the Rune
//! element it came from. The edge points at the source, so `affected-by` on a
//! Rune type reaches the synthetic class and everything that uses it.

use phero_ir::graph::{kinds, GraphEdge};
use phero_ir::rune::{RuneElement, RuneFile, RuneTypeRef};

use super::{ids, Builder, FileRef};

/// A Rune element as the graph sees it.
struct Element<'a> {
    kind: &'static str,
    name: String,
    element: &'a RuneElement,
}

fn elements(file: &RuneFile) -> Vec<Element<'_>> {
    file.elements
        .iter()
        .filter_map(|element| {
            let kind = ids::rune_element_kind(element.tag())?;
            let name = element.name()?;
            Some(Element {
                kind,
                name: ids::rune_name(&file.namespace, &[name]),
                element,
            })
        })
        .collect()
}

/// The `extends` target of an element (types, choices and enums).
fn super_type(element: &RuneElement) -> Option<&RuneTypeRef> {
    match element {
        RuneElement::Data(data) | RuneElement::Choice(data) => data.super_type.as_ref(),
        RuneElement::Enumeration(enumeration) => enumeration.super_type.as_ref(),
        _ => None,
    }
}

/// The named members of an element: attributes for a type, choice or
/// annotation, values for an enum, each with its type when it has one.
fn members<'a>(element: &Element<'a>) -> Vec<(&'static str, String, Option<&'a RuneTypeRef>)> {
    let qualify = |name: &str| ids::qualify(&[&element.name, name]);
    match element.element {
        RuneElement::Enumeration(enumeration) => enumeration
            .values
            .iter()
            .map(|value| (kinds::RUNE_ENUM_VALUE, qualify(&value.name), None))
            .collect(),
        RuneElement::Data(data) | RuneElement::Choice(data) => data
            .attributes
            .iter()
            .map(|a| (kinds::RUNE_ATTRIBUTE, qualify(&a.name), Some(&a.r#type)))
            .collect(),
        RuneElement::Annotation(annotation) => annotation
            .attributes
            .iter()
            .map(|a| (kinds::RUNE_ATTRIBUTE, qualify(&a.name), Some(&a.r#type)))
            .collect(),
        _ => Vec::new(),
    }
}

/// Emits the file node, the namespace, and every element and member.
pub(super) fn nodes(builder: &mut Builder, file: &FileRef, model: &RuneFile) {
    builder.add_node(ids::file_node(&file.display, &file.application));
    if !model.namespace.is_empty() {
        builder.add_named(
            kinds::RUNE_NAMESPACE,
            &file.display,
            &file.application,
            &model.namespace,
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
pub(super) fn edges(builder: &mut Builder, file: &FileRef, model: &RuneFile) {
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
            if let Some(resolved) = super_type(element.element).and_then(|t| t.resolved.as_deref())
            {
                if let Some(target) = rune_type(resolved) {
                    edges.push(GraphEdge::new(&id, &target.id, kinds::EXTENDS));
                }
            }
            for (kind, name, member_type) in members(&element) {
                let member_id = ids::node(kind, &file.display, &name);
                edges.push(GraphEdge::new(&member_id, &id, kinds::MEMBER_OF));
                if let Some(resolved) = member_type.and_then(|t| t.resolved.as_deref()) {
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

    /// The file's own entry of its compiled Rune model artifact.
    fn entry(key: &str, pool: &[(String, String)]) -> RuneFile {
        let model = compile_rune(&[key], pool, RuneSelection::Closure)
            .model
            .expect("the pool compiles");
        model
            .files
            .into_iter()
            .find(|file| file.name == key)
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
