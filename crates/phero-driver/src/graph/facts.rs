//! Design facts for editor hovers (ST7, pherolang#493): what a `.ddd`
//! artifact states about its nodes and classes that the graph's nodes and
//! edges do not carry — an operation's `when` guard and its resolved
//! `throws` (the prelude errors included, which have no node), and the
//! invariants a design declares on its class.
//!
//! The graph stays the wire artifact it was; these are read from the same
//! typed artifact the builder consumes, and keyed through the graph's `ids` module,
//! the one naming source, so a fact lands on exactly the node the graph
//! emits for its declaration.

use std::collections::BTreeMap;

use phero_ir::ddd::{DddModel, ErrorRef, ErrorScope};
use phero_ir::graph::kinds;
use phero_ir::TypeRef;

use super::ids;

/// What an operation's artifact entry states beyond its edges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationFacts {
    /// The `when (...)` guard, verbatim.
    pub condition: Option<String>,
    /// The resolved `throws` set in declared order: each error's name and
    /// the scope it resolved in (`prelude`, `application`, `module billing`).
    pub throws: Vec<(String, String)>,
}

impl OperationFacts {
    fn of(condition: &Option<String>, throws: &[ErrorRef]) -> Option<Self> {
        let facts = OperationFacts {
            condition: condition.clone(),
            throws: throws.iter().map(render_error).collect(),
        };
        (facts != OperationFacts::default()).then_some(facts)
    }
}

/// One resolved error reference: its name and its scope as text.
fn render_error(error: &ErrorRef) -> (String, String) {
    let scope = match (error.scope, &error.module) {
        (ErrorScope::Prelude, _) => "prelude".to_string(),
        (ErrorScope::Application, _) => "application".to_string(),
        (ErrorScope::Module, Some(module)) => format!("module {module}"),
        (ErrorScope::Module, None) => "module".to_string(),
    };
    (error.name.clone(), scope)
}

/// The hover facts one design artifact contributes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignFacts {
    /// Operation graph node id → what its entry states beyond its edges;
    /// only operations with a guard or a `throws` clause have an entry.
    pub operations: BTreeMap<String, OperationFacts>,
    /// Package-qualified class name (`nz.example.support.Ticket`) → the
    /// invariants its entity/value design declares, verbatim, in source
    /// order.
    pub invariants: BTreeMap<String, Vec<String>>,
}

/// Reads the hover facts of the design artifact at `display` (the
/// root-relative display path its graph nodes carry).
pub fn design_facts(model: &DddModel, display: &str) -> DesignFacts {
    let mut facts = DesignFacts::default();
    let application = ids::design_application_name(model, display);
    for module in &model.modules {
        let module_name = ids::module_name(&application, &module.name);
        for service in &module.services {
            let service_name = ids::service_name(&module_name, &service.name);
            for operation in &service.operations {
                if let Some(entry) = OperationFacts::of(&operation.condition, &operation.throws) {
                    let name = ids::service_operation_name(&service_name, &operation.name);
                    facts
                        .operations
                        .insert(ids::node(kinds::SERVICE_OPERATION, display, &name), entry);
                }
            }
        }
        for design in &module.designs {
            if let Some(repository) = &design.repository {
                let repository_name = ids::repository_name(&module_name, &repository.name);
                for operation in &repository.operations {
                    if let Some(entry) = OperationFacts::of(&operation.condition, &operation.throws)
                    {
                        let name =
                            ids::repository_operation_name(&repository_name, &operation.name);
                        facts.operations.insert(
                            ids::node(kinds::REPOSITORY_OPERATION, display, &name),
                            entry,
                        );
                    }
                }
            }
            let class_segment = design
                .class
                .as_deref()
                .map(ids::last_segment)
                .unwrap_or_default();
            for operation in &design.child_operations {
                if let Some(entry) = OperationFacts::of(&operation.condition, &operation.throws) {
                    let name =
                        ids::child_operation_name(&module_name, class_segment, &operation.name);
                    facts
                        .operations
                        .insert(ids::node(kinds::SERVICE_OPERATION, display, &name), entry);
                }
            }
            if design.invariants.is_empty() {
                continue;
            }
            if let Some(TypeRef::Class { package, name }) = &design.type_ref {
                facts
                    .invariants
                    .entry(ids::qualify(&[package, name]))
                    .or_default()
                    .extend(
                        design
                            .invariants
                            .iter()
                            .map(|invariant| invariant.expression.clone()),
                    );
            }
        }
    }
    facts
}
