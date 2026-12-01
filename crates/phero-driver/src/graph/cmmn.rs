//! `.cmmn` case-management emission: the case, its plan items, case-file
//! items, and roles, with the cross-layer joins the case makes — a service
//! task's `execute` (the designed operation), a decision task's `invokes`
//! (the decision service), the role → actor binding, the case file's
//! domain types, and every criterion on-part (`triggeredBy` — the plan
//! item, case-file item, or `.evt` event the criterion watches; pherolang#430),
//! plus one `triggeredBy` from the case to what its start trigger watches
//! (`criterion: start`, pherolang#463).

use phero_ir::cmmn::{CmmnModel, OnPart, PlanItem, PlanItemKind};
use phero_ir::graph::{kinds, GraphEdge};

use super::{ids, pooled_with, Builder, FileRef};

/// Emits the case file's nodes.
pub(super) fn nodes(builder: &mut Builder, file: &FileRef, model: &CmmnModel) {
    builder.add_node(ids::file_node(&file.display, &file.application));
    for case in &model.cases {
        builder.add_named(kinds::CASE, &file.display, &file.application, &case.name);
        for role in &case.roles {
            let name = ids::case_role_name(&case.name, &role.name);
            builder.add_named(kinds::CASE_ROLE, &file.display, &file.application, &name);
        }
        for item in &case.case_file {
            let name = ids::case_file_item_name(&case.name, &item.name);
            builder.add_named(
                kinds::CASE_FILE_ITEM,
                &file.display,
                &file.application,
                &name,
            );
        }
        for item in &case.plan_items {
            let name = ids::plan_item_name(&case.name, &item.name);
            builder.add_named(kinds::PLAN_ITEM, &file.display, &file.application, &name);
        }
    }
}

/// Emits the case file's edges.
pub(super) fn edges(builder: &mut Builder, file: &FileRef, model: &CmmnModel) {
    let mut edges: Vec<GraphEdge> = Vec::new();
    {
        let symbols = builder.symbols();
        let application = file.application.as_str();
        let display = file.display.as_str();
        for case in &model.cases {
            let case_id = ids::node(kinds::CASE, display, &case.name);
            // CM4 — the case outcome's emissions and its subscriptions.
            for event in &case.emits {
                pooled_with(
                    &mut edges,
                    &case_id,
                    kinds::EMITS,
                    symbols.events_named(&event.name, application),
                    &[],
                );
            }
            for subscription in &case.subscriptions {
                pooled_with(
                    &mut edges,
                    &case_id,
                    kinds::SUBSCRIBES,
                    symbols.events_named(&subscription.event.name, application),
                    &[],
                );
            }
            // pherolang#463 — the aggregate event that starts the case.
            if let Some(start) = &case.start {
                on_part_edge(
                    &mut edges,
                    symbols,
                    application,
                    &case.name,
                    &case_id,
                    "start",
                    &start.on,
                );
            }
            // CM3 — the capability starting the case requires.
            if let Some(capability) = &case.requires {
                super::pooled(
                    &mut edges,
                    &case_id,
                    kinds::CARRIES,
                    symbols.by_last_segment(kinds::CAPABILITY, capability, application),
                );
            }
            for role in &case.roles {
                let role_name = ids::case_role_name(&case.name, &role.name);
                let role_id = ids::node(kinds::CASE_ROLE, display, &role_name);
                edges.push(GraphEdge::new(
                    role_id.clone(),
                    case_id.clone(),
                    kinds::MEMBER_OF,
                ));
                // The role's optional `.actor` binding is authorization
                // metadata; it resolves as a capability or actor (the
                // `requires` row's `via = "roles"`).
                if let Some(actor) = &role.actor {
                    pooled_with(
                        &mut edges,
                        &role_id,
                        kinds::REQUIRES,
                        symbols.capability_or_actor(actor, application),
                        &[("via", "roles")],
                    );
                }
            }
            for item in &case.case_file {
                let item_name = ids::case_file_item_name(&case.name, &item.name);
                let item_id = ids::node(kinds::CASE_FILE_ITEM, display, &item_name);
                edges.push(GraphEdge::new(
                    item_id.clone(),
                    case_id.clone(),
                    kinds::MEMBER_OF,
                ));
                if let Some(target) = symbols.type_target(&item.ty, application) {
                    edges.push(
                        GraphEdge::new(item_id.clone(), target.id.clone(), kinds::TYPE_OF)
                            .attribute("field", &item.name),
                    );
                }
            }
            for item in &case.plan_items {
                let item_name = ids::plan_item_name(&case.name, &item.name);
                let item_id = ids::node(kinds::PLAN_ITEM, display, &item_name);
                edges.push(GraphEdge::new(
                    item_id.clone(),
                    case_id.clone(),
                    kinds::MEMBER_OF,
                ));
                plan_item_edges(&mut edges, symbols, application, &case.name, &item_id, item);
            }
        }
    }
    for edge in edges {
        builder.add_edge(edge);
    }
}

/// One plan item's cross-layer edges.
fn plan_item_edges(
    edges: &mut Vec<GraphEdge>,
    symbols: &super::resolve::Symbols,
    application: &str,
    case_name: &str,
    item_id: &str,
    item: &PlanItem,
) {
    // CM4 — a milestone's emissions.
    for event in &item.emits {
        pooled_with(
            edges,
            item_id,
            kinds::EMITS,
            symbols.events_named(&event.name, application),
            &[],
        );
    }
    // CM3 — a human task's or discretionary item's required capability:
    // case work carries authority exactly like a designed operation, so the
    // cross-policy analytics see it.
    if let Some(capability) = &item.requires {
        super::pooled(
            edges,
            item_id,
            kinds::CARRIES,
            symbols.by_last_segment(kinds::CAPABILITY, capability, application),
        );
    }
    match &item.kind {
        PlanItemKind::Service(service) => {
            // `execute <alias>.Service.operation` — the driver's own
            // resolution spelling: the trailing two segments name the
            // designed operation.
            let suffix = ids::trailing(&service.execute, 2);
            pooled_with(
                edges,
                item_id,
                kinds::EXECUTES,
                symbols.by_suffix(kinds::SERVICE_OPERATION, &suffix, application),
                &[],
            );
        }
        PlanItemKind::Task(task) => {
            if let Some(performer) = &task.performer {
                let role_name = ids::case_role_name(case_name, performer);
                if let Some(target) = symbols.one(kinds::CASE_ROLE, &role_name, application) {
                    edges.push(GraphEdge::new(
                        item_id,
                        target.id.clone(),
                        kinds::ASSIGNED_TO,
                    ));
                }
            }
        }
        PlanItemKind::Milestone | PlanItemKind::Timer(_) | PlanItemKind::Stage(_) => {}
    }
    if let Some(binding) = &item.decision_task {
        // `invokes <Model>.Service` — the trailing segment names the
        // decision service (or, when the model exposes a decision directly,
        // that decision).
        let suffix = ids::last_segment(&binding.invokes);
        let pin = binding.pin.as_ref().map(|pin| match pin {
            phero_ir::dmn::VersionPin::Compatible => "compatible".to_string(),
            phero_ir::dmn::VersionPin::Exact(version) => version.clone(),
        });
        pooled_with(
            edges,
            item_id,
            kinds::INVOKES_DECISION,
            symbols.decision_target(suffix, application),
            &[("via", "decision"), ("pin", pin.as_deref().unwrap_or(""))],
        );
    }
    criterion_edges(edges, symbols, application, case_name, item_id, item);
}

/// One plan item's criterion edges: every on-part of every `entry`/`exit`
/// criterion, in declaration order, emits `triggeredBy` from the plan item
/// to what it watches. Case members resolve within the case (the
/// `<Case>.<Item>` names); a bare on-part resolves as an event of the
/// application by last segment, pooled (several matches flag `ambiguous`).
/// An unresolvable on-part emits nothing — the compiler already reported
/// it.
fn criterion_edges(
    edges: &mut Vec<GraphEdge>,
    symbols: &super::resolve::Symbols,
    application: &str,
    case_name: &str,
    item_id: &str,
    item: &PlanItem,
) {
    let criteria = item
        .entry
        .iter()
        .map(|criterion| ("entry", criterion))
        .chain(item.exit.iter().map(|criterion| ("exit", criterion)));
    for (side, criterion) in criteria {
        for part in &criterion.on_parts {
            on_part_edge(edges, symbols, application, case_name, item_id, side, part);
        }
    }
}

/// One on-part's `triggeredBy` edge from `source_id` (a plan item, or the
/// case for its start trigger), its `criterion` attribute naming the side
/// (`entry`, `exit`, or `start`).
fn on_part_edge(
    edges: &mut Vec<GraphEdge>,
    symbols: &super::resolve::Symbols,
    application: &str,
    case_name: &str,
    item_id: &str,
    side: &str,
    part: &OnPart,
) {
    let (target, transition) = match part {
        OnPart::Item { item, event } => (
            symbols.one(
                kinds::PLAN_ITEM,
                &ids::plan_item_name(case_name, item),
                application,
            ),
            event.as_str(),
        ),
        OnPart::CaseFile { item, transition } => (
            symbols.one(
                kinds::CASE_FILE_ITEM,
                &ids::case_file_item_name(case_name, item),
                application,
            ),
            transition.as_str(),
        ),
        OnPart::Event(name) => {
            pooled_with(
                edges,
                item_id,
                kinds::TRIGGERED_BY,
                symbols.events_named(name, application),
                &[("criterion", side)],
            );
            return;
        }
        // CM2 — a machine transition of the referenced aggregate is a
        // transition of the case-file item that holds it.
        OnPart::Transition { item, trigger, .. } => (
            symbols.one(
                kinds::CASE_FILE_ITEM,
                &ids::case_file_item_name(case_name, item),
                application,
            ),
            trigger.as_str(),
        ),
        // CM2 — a domain event an operation of the aggregate emits: the
        // criterion is triggered by that event.
        OnPart::DomainEvent { event, .. } => {
            pooled_with(
                edges,
                item_id,
                kinds::TRIGGERED_BY,
                symbols.events_named(&event.name, application),
                &[("criterion", side)],
            );
            return;
        }
    };
    if let Some(target) = target {
        edges.push(
            GraphEdge::new(item_id, target.id.clone(), kinds::TRIGGERED_BY)
                .attribute("criterion", side)
                .attribute("transition", transition),
        );
    }
}
