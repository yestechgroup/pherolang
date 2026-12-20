//! `.ddd` design emission: the application, its modules, application
//! services and operations, designed repositories and searches, and the
//! per-class lifecycle state machines with their transitions.
//!
//! Edge resolution here mirrors the compiler's joins:
//!
//! - capability clauses (`capability X` on an operation or search) pool
//!   union-wide against the actor layer (`carries`);
//! - `emits` names pool union-wide against the event contracts (`emits`);
//! - `invokes` / `inject decision` names resolve against the decision models
//!   (`invokesDecision`, with the version pin as an attribute);
//! - delegations forward to a repository or service operation
//!   (`forwardsTo`);
//! - the designed class resolves against the domain (`designs`, `typeOf`),
//!   and a machine's transitions bind the workflow operations that trigger
//!   them (`triggers`).

use phero_ir::ddd::{DddModel, Design, ErrorRef, Module, ServiceOperation, StateMachine};
use phero_ir::graph::{kinds, GraphEdge};

use super::resolve::Symbols;
use super::{ids, pooled, pooled_with, Builder, FileRef};

/// The design's local name segment for the graph's design-derived node names
/// (`stateMachine`, child operations): the authored class's last segment, or
/// the DTO boundary name for a class-less standalone DTO (DD3).
fn design_name_segment(design: &Design) -> String {
    design
        .class
        .as_deref()
        .map(|class| ids::last_segment(class).to_string())
        .or_else(|| dto_boundary_node(design).map(str::to_string))
        .unwrap_or_default()
}

/// The DTO boundary name that owns its own graph node (DD3): a projection
/// and a standalone DTO. A mirror DTO's boundary name is its source class —
/// the `.mox` node already represents it — so it returns `None` and the
/// graph emits no second node.
fn dto_boundary_node(design: &Design) -> Option<&str> {
    let shape = design.dto_shape.as_ref()?;
    match design.class.as_deref().map(ids::last_segment) {
        Some(class) if class == shape.name => None,
        _ => Some(shape.name.as_str()),
    }
}

/// Emits the design file's nodes.
pub(super) fn nodes(builder: &mut Builder, file: &FileRef, model: &DddModel) {
    builder.add_node(ids::file_node(&file.display, &file.application));
    let application = ids::design_application_name(model, &file.display);
    builder.add_named(
        kinds::DESIGN_APPLICATION,
        &file.display,
        &file.application,
        &application,
    );
    for error in &model.errors {
        builder.add_named(
            kinds::ERROR,
            &file.display,
            &file.application,
            &ids::error_name(&application, &error.name),
        );
    }
    for module in &model.modules {
        let module_name = ids::module_name(&application, &module.name);
        builder.add_named(
            kinds::MODULE,
            &file.display,
            &file.application,
            &module_name,
        );
        for error in &module.errors {
            builder.add_named(
                kinds::ERROR,
                &file.display,
                &file.application,
                &ids::error_name(&module_name, &error.name),
            );
        }
        for service in &module.services {
            let service_name = ids::service_name(&module_name, &service.name);
            builder.add_named(
                kinds::SERVICE,
                &file.display,
                &file.application,
                &service_name,
            );
            for operation in &service.operations {
                let operation_name = ids::service_operation_name(&service_name, &operation.name);
                builder.add_named(
                    kinds::SERVICE_OPERATION,
                    &file.display,
                    &file.application,
                    &operation_name,
                );
            }
        }
        for design in &module.designs {
            if let Some(repository) = &design.repository {
                let repository_name = ids::repository_name(&module_name, &repository.name);
                builder.add_named(
                    kinds::REPOSITORY,
                    &file.display,
                    &file.application,
                    &repository_name,
                );
                for operation in &repository.operations {
                    let operation_name =
                        ids::repository_operation_name(&repository_name, &operation.name);
                    builder.add_named(
                        kinds::REPOSITORY_OPERATION,
                        &file.display,
                        &file.application,
                        &operation_name,
                    );
                }
            }
            // A projection/standalone DTO owns a named boundary node (DD3):
            // the graph's `dto` kind. A mirror DTO's name is the source
            // class, whose `.mox` node already exists, so it emits none.
            if let Some(dto) = dto_boundary_node(design) {
                builder.add_named(
                    kinds::DTO,
                    &file.display,
                    &file.application,
                    &ids::dto_name(&module_name, dto),
                );
            }
            let class_segment = design_name_segment(design);
            if let Some(machine) = &design.machine {
                let machine_name = ids::state_machine_name(&module_name, &class_segment);
                builder.add_named_attr(
                    kinds::STATE_MACHINE,
                    &file.display,
                    &file.application,
                    &machine_name,
                    "field",
                    &machine.field,
                );
                for (transition_name, _) in ids::machine_transitions(&machine_name, machine) {
                    builder.add_named(
                        kinds::TRANSITION,
                        &file.display,
                        &file.application,
                        &transition_name,
                    );
                }
            }
            for operation in &design.child_operations {
                let operation_name =
                    ids::child_operation_name(&module_name, &class_segment, &operation.name);
                builder.add_named(
                    kinds::SERVICE_OPERATION,
                    &file.display,
                    &file.application,
                    &operation_name,
                );
            }
        }
        for search in &module.searches {
            let search_name = ids::search_name(&module_name, &search.name);
            builder.add_named(
                kinds::SEARCH,
                &file.display,
                &file.application,
                &search_name,
            );
        }
    }
}

/// Emits the design file's edges.
pub(super) fn edges(builder: &mut Builder, file: &FileRef, model: &DddModel) {
    let mut edges: Vec<GraphEdge> = Vec::new();
    {
        let symbols = builder.symbols();
        let application = file.application.as_str();
        let display = file.display.as_str();
        let application_name = ids::design_application_name(model, display);
        let application_id = ids::node(kinds::DESIGN_APPLICATION, display, &application_name);
        let base = model
            .application
            .as_ref()
            .and_then(|application| application.base.clone());
        for error in &model.errors {
            let error_id = ids::node(
                kinds::ERROR,
                display,
                &ids::error_name(&application_name, &error.name),
            );
            edges.push(GraphEdge::new(
                error_id,
                application_id.clone(),
                kinds::MEMBER_OF,
            ));
        }
        for module in &model.modules {
            module_edges(
                &mut edges,
                symbols,
                application,
                display,
                base.as_deref(),
                &application_name,
                &application_id,
                module,
            );
        }
    }
    for edge in edges {
        builder.add_edge(edge);
    }
}

/// One module's edges: membership, the service/repository/search joins, the
/// machine transitions, and the trigger bindings.
#[allow(clippy::too_many_arguments)]
fn module_edges(
    edges: &mut Vec<GraphEdge>,
    symbols: &Symbols,
    application: &str,
    display: &str,
    base: Option<&str>,
    application_name: &str,
    application_id: &str,
    module: &Module,
) {
    let module_name = ids::module_name(application_name, &module.name);
    let module_id = ids::node(kinds::MODULE, display, &module_name);
    edges.push(GraphEdge::new(
        module_id.clone(),
        application_id,
        kinds::MEMBER_OF,
    ));
    for error in &module.errors {
        let error_id = ids::node(
            kinds::ERROR,
            display,
            &ids::error_name(&module_name, &error.name),
        );
        edges.push(GraphEdge::new(
            error_id,
            module_id.clone(),
            kinds::MEMBER_OF,
        ));
    }

    // CM1 (ADR 0014; pherolang#454) — the module owns its `.cmmn` cases: one
    // `owns` edge module → case. The case node is the one the case file
    // already contributes to this application; the member path resolves
    // relative to the declaring file, falling back to the application's
    // cases of that name (a fragment-declared member).
    for owned in &module.cases {
        let candidates = symbols.all(kinds::CASE, &owned.case.name, application);
        let at_path: Vec<&super::resolve::Symbol> = candidates
            .iter()
            .copied()
            .filter(|symbol| crate::union::import_matches(&owned.source, display, &symbol.file))
            .collect();
        pooled(
            edges,
            &module_id,
            kinds::OWNS,
            if at_path.is_empty() {
                candidates
            } else {
                at_path
            },
        );
    }

    // Service operations, kept for the trigger pass at the end of the module.
    let mut operations: Vec<(String, String, &ServiceOperation)> = Vec::new();
    for service in &module.services {
        let service_name = ids::service_name(&module_name, &service.name);
        let service_id = ids::node(kinds::SERVICE, display, &service_name);
        edges.push(GraphEdge::new(
            service_id.clone(),
            module_id.clone(),
            kinds::MEMBER_OF,
        ));
        for operation in &service.operations {
            let operation_name = ids::service_operation_name(&service_name, &operation.name);
            let operation_id = ids::node(kinds::SERVICE_OPERATION, display, &operation_name);
            edges.push(GraphEdge::new(
                operation_id.clone(),
                service_id.clone(),
                kinds::MEMBER_OF,
            ));
            operation_edges(
                edges,
                symbols,
                application,
                application_name,
                &operation_id,
                operation,
            );
            operations.push((operation.name.clone(), operation_id, operation));
        }
        for dependency in &service.dependencies {
            // `inject <Repository>` — the declared dependency is a repository
            // design node when one of that name exists (a dependency naming
            // another service is not an injection the table describes).
            pooled(
                edges,
                &service_id,
                kinds::INJECTS,
                symbols.by_last_segment(kinds::REPOSITORY, dependency, application),
            );
        }
        for dependency in &service.decision_dependencies {
            let pin = pin_of(&service.decision_dependency_pins, dependency);
            let targets = symbols.decision_target(dependency, application);
            pooled_with(
                edges,
                &service_id,
                kinds::INVOKES_DECISION,
                targets,
                &[("via", "inject"), ("pin", pin.as_deref().unwrap_or(""))],
            );
        }
    }

    // Machines, kept for the trigger pass.
    let mut machines: Vec<(String, &Design, &StateMachine)> = Vec::new();
    for design in &module.designs {
        let class = design
            .class
            .as_deref()
            .and_then(|class| symbols.resolve_class(class, base, application));
        // A projection/standalone DTO's boundary node designs its source
        // class (a standalone DTO has none).
        if let Some(dto) = dto_boundary_node(design) {
            let dto_node = ids::dto_name(&module_name, dto);
            let dto_id = ids::node(kinds::DTO, display, &dto_node);
            edges.push(GraphEdge::new(
                dto_id.clone(),
                module_id.clone(),
                kinds::MEMBER_OF,
            ));
            if let Some(class) = &class {
                edges.push(
                    GraphEdge::new(dto_id, class.id.clone(), kinds::DESIGNS)
                        .attribute("via", "dto"),
                );
            }
        }
        if let Some(repository) = &design.repository {
            let repository_name = ids::repository_name(&module_name, &repository.name);
            let repository_id = ids::node(kinds::REPOSITORY, display, &repository_name);
            edges.push(GraphEdge::new(
                repository_id.clone(),
                module_id.clone(),
                kinds::MEMBER_OF,
            ));
            if let Some(class) = &class {
                edges.push(
                    GraphEdge::new(repository_id.clone(), class.id.clone(), kinds::DESIGNS)
                        .attribute("via", "repository"),
                );
            }
            for operation in &repository.operations {
                let operation_name =
                    ids::repository_operation_name(&repository_name, &operation.name);
                let operation_id = ids::node(kinds::REPOSITORY_OPERATION, display, &operation_name);
                edges.push(GraphEdge::new(
                    operation_id.clone(),
                    repository_id.clone(),
                    kinds::MEMBER_OF,
                ));
                if let Some(return_type) = &operation.return_type {
                    if let Some(target) = symbols.ddd_type_target(return_type, application) {
                        edges.push(
                            GraphEdge::new(operation_id.clone(), target.id.clone(), kinds::TYPE_OF)
                                .attribute("role", "return"),
                        );
                    }
                }
                for param in &operation.params {
                    if let Some(target) = symbols.ddd_type_target(&param.type_, application) {
                        edges.push(
                            GraphEdge::new(operation_id.clone(), target.id.clone(), kinds::TYPE_OF)
                                .attribute("role", "param")
                                .attribute("field", &param.name),
                        );
                    }
                }
                throw_edges(
                    edges,
                    symbols,
                    application,
                    application_name,
                    &operation_id,
                    &operation.throws,
                );
                // DD9: a query's `capability` clause is the read
                // authorization — the same `carries` edge a service
                // operation's clause emits, so coverage and the read
                // analytics see it.
                for capability in &operation.capabilities {
                    pooled(
                        edges,
                        &operation_id,
                        kinds::CARRIES,
                        symbols.by_last_segment(kinds::CAPABILITY, &capability.name, application),
                    );
                }
            }
        }
        // The designed class's local name: the node table's `<Class>` segment
        // (an authored `pkg::Class` spelling is qualified, not a local name;
        // a class-less DTO falls back to its boundary name).
        let class_segment = design_name_segment(design);
        if let Some(machine) = &design.machine {
            let machine_name = ids::state_machine_name(&module_name, &class_segment);
            let machine_id = ids::node(kinds::STATE_MACHINE, display, &machine_name);
            edges.push(GraphEdge::new(
                machine_id.clone(),
                module_id.clone(),
                kinds::MEMBER_OF,
            ));
            let enum_target = symbols.type_target(&machine.enum_type, application);
            for (transition_name, _) in ids::machine_transitions(&machine_name, machine) {
                let transition_id = ids::node(kinds::TRANSITION, display, &transition_name);
                edges.push(GraphEdge::new(
                    transition_id.clone(),
                    machine_id.clone(),
                    kinds::MEMBER_OF,
                ));
                if let Some(target) = enum_target {
                    edges.push(
                        GraphEdge::new(transition_id.clone(), target.id.clone(), kinds::TYPE_OF)
                            .attribute("field", &machine.field),
                    );
                }
            }
            machines.push((machine_name, design, machine));
        }
        for operation in &design.child_operations {
            let operation_name =
                ids::child_operation_name(&module_name, &class_segment, &operation.name);
            let operation_id = ids::node(kinds::SERVICE_OPERATION, display, &operation_name);
            edges.push(GraphEdge::new(
                operation_id.clone(),
                module_id.clone(),
                kinds::MEMBER_OF,
            ));
            operation_edges(
                edges,
                symbols,
                application,
                application_name,
                &operation_id,
                operation,
            );
        }
    }

    for search in &module.searches {
        let search_name = ids::search_name(&module_name, &search.name);
        let search_id = ids::node(kinds::SEARCH, display, &search_name);
        edges.push(GraphEdge::new(
            search_id.clone(),
            module_id.clone(),
            kinds::MEMBER_OF,
        ));
        let class = symbols.resolve_class(&search.entity, base, application);
        if let Some(class) = &class {
            edges.push(
                GraphEdge::new(search_id.clone(), class.id.clone(), kinds::DESIGNS)
                    .attribute("via", "search"),
            );
        }
        for capability in &search.capabilities {
            pooled(
                edges,
                &search_id,
                kinds::CARRIES,
                symbols.by_last_segment(kinds::CAPABILITY, capability, application),
            );
        }
        if let Some(class) = &class {
            for field in &search.text {
                reads_feature(
                    edges,
                    symbols,
                    application,
                    &search_id,
                    class,
                    &field.property,
                    "text",
                );
            }
            for filter in &search.filters {
                reads_feature(
                    edges,
                    symbols,
                    application,
                    &search_id,
                    class,
                    &filter.property,
                    "filter",
                );
            }
            for sort in &search.sort {
                reads_feature(
                    edges,
                    symbols,
                    application,
                    &search_id,
                    class,
                    &sort.property,
                    "sort",
                );
            }
        }
    }

    // Trigger bindings: an operation triggers the transition whose action
    // name it carries (its explicit `transition` clause, else its own name
    // against the transition's `via` trigger / derived lowerCamel action).
    for (machine_name, design, machine) in &machines {
        for (transition_name, transition) in ids::machine_transitions(machine_name, machine) {
            let transition_id = ids::node(kinds::TRANSITION, display, &transition_name);
            let action = transition
                .trigger
                .clone()
                .unwrap_or_else(|| ids::lower_camel(&transition.to));
            let mut candidates: Vec<&String> = Vec::new();
            for (operation_name, operation_id, operation) in &operations {
                // The explicit binding wins; without one, an operation named
                // for the transition's action is the trigger's workflow twin.
                let binds = operation_binds_transition(operation, design, machine, &action)
                    || (operation.transition.is_none()
                        && operation_name.eq_ignore_ascii_case(&action));
                if binds {
                    candidates.push(operation_id);
                }
            }
            candidates.sort();
            candidates.dedup();
            let ambiguous = candidates.len() > 1;
            for operation_id in candidates {
                let mut edge =
                    GraphEdge::new(operation_id.clone(), transition_id.clone(), kinds::TRIGGERS);
                if ambiguous {
                    edge = edge.attribute("ambiguous", "true");
                }
                edges.push(edge);
            }
        }
    }
}

/// `true` when an operation's explicit `transition` clause names this
/// machine's transition (the #176 binding): the trigger matches and, when the
/// clause qualifies the machine, the qualifier is the machine's enum type (or
/// its designed class). A delegation must target this machine's repository
/// when the module has several machines.
fn operation_binds_transition(
    operation: &ServiceOperation,
    design: &Design,
    machine: &StateMachine,
    action: &str,
) -> bool {
    let Some(binding) = &operation.transition else {
        return false;
    };
    if binding.trigger != *action {
        return false;
    }
    if let Some(qualifier) = &binding.machine {
        let enum_name = match &machine.enum_type {
            phero_ir::TypeRef::Enum { name, .. } => Some(name.as_str()),
            _ => None,
        };
        if enum_name != Some(qualifier.as_str())
            && design.class.as_deref() != Some(qualifier.as_str())
        {
            return false;
        }
    }
    // The bound record's repository: a delegation's target, else a body
    // operation's receiver (pherolang#527).
    let bound = operation
        .delegation
        .as_ref()
        .map(|delegation| ids::last_segment(&delegation.target))
        .or(operation.body_receiver.as_deref());
    if let (Some(bound), Some(repository)) = (bound, &design.repository) {
        if bound != repository.name {
            return false;
        }
    }
    true
}

/// Emits one service operation's edges: capabilities, the signature's
/// `typeOf` edges, emissions, decision invocations, and the delegation's
/// forward.
fn operation_edges(
    edges: &mut Vec<GraphEdge>,
    symbols: &Symbols,
    application: &str,
    application_name: &str,
    operation_id: &str,
    operation: &ServiceOperation,
) {
    for capability in &operation.capabilities {
        pooled(
            edges,
            operation_id,
            kinds::CARRIES,
            symbols.by_last_segment(kinds::CAPABILITY, capability, application),
        );
    }
    if let Some(return_type) = &operation.return_type {
        if let Some(target) = symbols.ddd_type_target(return_type, application) {
            edges.push(
                GraphEdge::new(operation_id, target.id.clone(), kinds::TYPE_OF)
                    .attribute("role", "return"),
            );
        }
    }
    for param in &operation.params {
        if let Some(target) = symbols.ddd_type_target(&param.type_, application) {
            edges.push(
                GraphEdge::new(operation_id, target.id.clone(), kinds::TYPE_OF)
                    .attribute("role", "param")
                    .attribute("field", &param.name),
            );
        }
    }
    for (index, event) in operation.emits.iter().enumerate() {
        let targets = symbols.events_named(event, application);
        let ambiguous = targets.len() > 1;
        // The owning arm (EV2, epic pherolang#381), spelled as authored.
        let arm = operation
            .emitted_refs
            .get(index)
            .and_then(|reference| reference.arm.as_ref())
            .map(|arm| match &arm.machine {
                Some(machine) => format!("{machine}.{}", arm.trigger),
                None => arm.trigger.clone(),
            });
        for target in targets {
            let mut edge = GraphEdge::new(operation_id, target.id.clone(), kinds::EMITS);
            if let Some(when) = &operation.condition {
                edge = edge.when(when);
            }
            if ambiguous {
                edge = edge.attribute("ambiguous", "true");
            }
            if let Some(arm) = &arm {
                edge = edge.attribute("arm", arm);
            }
            edges.push(edge);
        }
    }
    for invoke in &operation.invokes {
        let pin = pin_of(&operation.decision_pins, invoke);
        pooled_with(
            edges,
            operation_id,
            kinds::INVOKES_DECISION,
            symbols.decision_target(invoke, application),
            &[("via", "invokes"), ("pin", pin.as_deref().unwrap_or(""))],
        );
    }
    throw_edges(
        edges,
        symbols,
        application,
        application_name,
        operation_id,
        &operation.throws,
    );
    if let Some(delegation) = &operation.delegation {
        let suffix = ids::qualify(&[&delegation.target, &delegation.operation]);
        let mut targets = symbols.by_suffix(kinds::REPOSITORY_OPERATION, &suffix, application);
        if targets.is_empty() {
            targets = symbols.by_suffix(kinds::SERVICE_OPERATION, &suffix, application);
        }
        // A delegation naming its own operation is not a forward.
        targets.retain(|target| target.id != operation_id);
        pooled_with(
            edges,
            operation_id,
            kinds::FORWARDS_TO,
            targets,
            &[("operation", &delegation.operation)],
        );
    }
    // A composite's steps (pherolang#525): one `composes` edge per step,
    // resolved by the `Service.operation` suffix like a delegation.
    for (index, step) in operation.steps.iter().enumerate() {
        let suffix = ids::qualify(&[&step.service, &step.operation]);
        let mut targets = symbols.by_suffix(kinds::SERVICE_OPERATION, &suffix, application);
        targets.retain(|target| target.id != operation_id);
        let position = index.to_string();
        pooled_with(
            edges,
            operation_id,
            kinds::COMPOSES,
            targets,
            &[("operation", &step.operation), ("step", &position)],
        );
    }
}

/// Emits an operation's `throws` edges (DD7): each resolved reference names
/// a declared error node. A prelude reference is implicit — the prelude is
/// never declared in the artifact and has no node — so it emits no edge
/// (consumers know its fixed shape). The reference's scope and module make
/// the target name deterministic; resolution still goes through the symbol
/// table so a hand-edited artifact cannot invent an edge.
fn throw_edges(
    edges: &mut Vec<GraphEdge>,
    symbols: &Symbols,
    application: &str,
    application_name: &str,
    operation_id: &str,
    throws: &[ErrorRef],
) {
    for reference in throws {
        let prefix = match reference.scope {
            phero_ir::ddd::ErrorScope::Application => application_name.to_string(),
            phero_ir::ddd::ErrorScope::Module => {
                let Some(module) = &reference.module else {
                    continue;
                };
                ids::module_name(application_name, module)
            }
            phero_ir::ddd::ErrorScope::Prelude => continue,
        };
        let name = ids::error_name(&prefix, &reference.name);
        if let Some(target) = symbols.one(kinds::ERROR, &name, application) {
            edges.push(GraphEdge::new(
                operation_id,
                target.id.clone(),
                kinds::THROWS,
            ));
        }
    }
}

/// Emits the `readsFeature` edges of one search entry.
fn reads_feature(
    edges: &mut Vec<GraphEdge>,
    symbols: &Symbols,
    application: &str,
    source: &str,
    class: &super::resolve::Symbol,
    property: &str,
    via: &str,
) {
    let feature = ids::qualify(&[&class.name, property]);
    if let Some(target) = symbols.one(kinds::FEATURE, &feature, application) {
        edges.push(
            GraphEdge::new(source, target.id.clone(), kinds::READS_FEATURE).attribute("via", via),
        );
    }
}

/// The version pin of one reference, in the graph's attribute spelling
/// (`compatible` for `version compatible`, the version string for an exact
/// pin).
fn pin_of(pins: &[phero_ir::ddd::DecisionPin], name: &str) -> Option<String> {
    pins.iter()
        .find(|pin| pin.name == name)
        .map(|pin| match &pin.pin {
            phero_ir::dmn::VersionPin::Compatible => "compatible".to_string(),
            phero_ir::dmn::VersionPin::Exact(version) => version.clone(),
        })
}
