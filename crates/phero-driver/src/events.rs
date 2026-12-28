//! Semantic lowering and validation for `.evt` event-contract sources: the
//! `.evt` counterpart of [`crate::lower`].
//!
//! This module is salsa-free; the driver's tracked queries call into it via
//! [`compile_evt_file`]. The normative contract — entry points, the
//! resolution rule, and the validation rules — is documented on
//! [`compile_evt_str`](crate::compile_evt_str).
//!
//! The engine mirrors [`crate::lower::compile_actor_file`]: parse
//! diagnostics and domain diagnostics propagate under their own file paths,
//! the `.evt` file's own diagnostics are tagged with its path, and any
//! error-severity diagnostic anywhere drops the artifact. Event field types
//! resolve through the shared domain namespace helper
//! ([`crate::lower::resolve_ddd_type`]) — never re-implemented here.

use phero_diagnostics::domain::{
    E_IMPORTED_FILE_NOT_PROVIDED, E_INVALID_CONDITION, E_NON_BOOLEAN_CONDITION,
};
use phero_diagnostics::evt::{
    E_DUPLICATE_CONTRACT_NAME, E_EMPTY_CLOUDEVENTS_ATTRIBUTE, E_EMPTY_SUBSCRIPTION,
    E_INTERNAL_EVENT_PUBLISHED, E_INVALID_DELIVERY, E_INVALID_EVENT_VERSION, E_INVALID_MAPPING,
    E_MAPPING_BINDING_TYPE, E_MAPPING_FIELD, E_UNKNOWN_CONTRACT_EVENT, E_UNKNOWN_MAPPING_EVENT,
    E_UNKNOWN_PII_FIELD,
};
use phero_ir::events::{ChannelDef, CloudEventsAttributes, DeliveryMode, EventDef, EventModel};
use phero_syntax::ast as dsl;
use phero_syntax::Span;

use crate::conditions::{
    check_condition, when_interior, ConditionSpanning, ConditionTriage, ConditionWording,
    LintWording, ParseErrorPolicy,
};
use crate::diagnostic::Diagnostic;
use crate::engine_common;
use crate::lower::{self, DomainUnit};
use crate::pipeline;

/// The closed delivery-mode vocabulary of a `delivery` block's `mode`
/// entry (the transition-vocabulary discipline: the words live in the
/// driver, not in the syntax).
const DELIVERY_MODES: [&str; 3] = ["at_most_once", "at_least_once", "effectively_once"];

/// Lowers and validates one parsed `.evt` file against its imported domain
/// models. Returns the event-contract artifact (or `None` when any
/// error-severity diagnostic was produced anywhere) plus the diagnostics
/// from every file, each tagged with its path.
///
/// See [`compile_evt_str`](crate::compile_evt_str) for the normative
/// contract.
pub(crate) fn compile_evt_file(
    path: &str,
    source: &str,
    ast: Option<&dsl::EvtFile>,
    parse_diagnostics: &[Diagnostic],
    domains: &[DomainUnit],
) -> (Option<EventModel>, Vec<(String, Diagnostic)>) {
    // Import resolution: each import must name one of the provided domains
    // (duplicates are fine — the domain joins the union once).
    let imports = ast.map(|file| file.imports.as_slice()).unwrap_or_default();
    let mut import_diagnostics = Vec::new();
    for import in imports {
        if !domains.iter().any(|unit| unit.path == import.path) {
            import_diagnostics.push(
                Diagnostic::error(
                    format!("imported file \"{}\" was not provided", import.path),
                    Some(import.span),
                )
                .numbered(E_IMPORTED_FILE_NOT_PROVIDED),
            );
        }
    }

    let diags = pipeline::engine_diags(path, parse_diagnostics, import_diagnostics, domains);

    let Some(ast) = ast else {
        return (None, diags);
    };

    // The `.evt` file's own diagnostics collect here (tagged with `path` at
    // the end), after the parse/import/domain diagnostics. They are grouped
    // by declaration kind — events, then channels, then subscriptions — each
    // group in source order, matching the artifact's declaration order.
    let mut local: Vec<Diagnostic> = Vec::new();
    let packages = lower::domain_namespaces(domains);

    let mut model = EventModel::new();

    // Events: unique names, then payload fields (unique names, resolved
    // types) in declaration order, the governance metadata (`pii` names
    // declared payload fields), and the CloudEvents attributes (non-empty
    // `type`/`source`).
    let mut event_names: Vec<(String, Span)> = Vec::new();
    for event in &ast.events {
        // Rule e — event names are unique within the file.
        engine_common::register_unique_declared(
            &mut event_names,
            E_DUPLICATE_CONTRACT_NAME,
            &event.name.text,
            event.name.span,
            "event",
            &mut local,
        );

        let mut event_out = EventDef::new(event.name.text.clone());
        // pherolang#462 — the version is the event's compatibility contract
        // (`artifact check --against`, EVC4/EVC5): a strict `X.Y.Z`, kept
        // verbatim.
        if let Some(version) = &event.version {
            if phero_ir::version::strict_version(version).is_none() {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_INVALID_EVENT_VERSION} invalid version '{version}' on event '{}'",
                            event.name.text
                        ),
                        Some(event.name.span),
                    )
                    .with_help("an event version is `MAJOR.MINOR.PATCH`, e.g. `version \"1.2.0\"`"),
                );
            }
        }
        event_out.version = event.version.clone();
        // Governance metadata rides through verbatim — labels the driver
        // never interprets (the retention period stays whatever string the
        // source authored, e.g. `7y`).
        event_out.owner = event.owner.as_ref().map(|owner| owner.text.clone());
        event_out.classification = event
            .classification
            .as_ref()
            .map(|classification| classification.text.clone());
        event_out.retention = event.retention.clone();

        let mut field_names: Vec<String> = Vec::new();
        for field in &event.fields {
            // Extra rule — payload field names are unique within their
            // event (the wire contract documents the uniqueness as a
            // driver concern).
            engine_common::register_unique(
                &mut field_names,
                E_DUPLICATE_CONTRACT_NAME,
                &field.name.text,
                field.name.span,
                format!(
                    "duplicate payload field '{}' in event '{}'",
                    field.name.text, event.name.text
                ),
                Some("a payload field is declared once per event"),
                &mut local,
            );

            // Rule b — the field type resolves against the domain namespace
            // (any declared kind) or is a primitive. The parser recovers a
            // missing field type as a type reference with no segments; the
            // syntax error ("expected a field type") already reported it, so
            // resolution is skipped for exactly that recovery shape and the
            // failure placeholder stands (the artifact is dropped whenever
            // errors exist).
            let ty = if field.ty.name.segments.is_empty() {
                phero_ir::TypeRef::Class {
                    package: String::new(),
                    name: String::new(),
                }
            } else {
                lower::resolve_ddd_type(&field.ty, &packages, None, &mut local)
            };
            event_out.fields.push(phero_ir::events::EventField::new(
                field.name.text.clone(),
                ty,
            ));
        }

        // Rule 9 — `pii` entries must name declared payload fields (after
        // the fields, in source order, whatever the source's member order).
        for field in &event.pii {
            if !field_names.contains(&field.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "unknown payload field '{}' in pii of event '{}'",
                            field.text, event.name.text
                        ),
                        Some(field.span),
                    )
                    .numbered(E_UNKNOWN_PII_FIELD)
                    .with_help("pii entries must name payload fields of the same event")
                    .with_suggestion(&field.text, &field_names),
                );
            } else {
                event_out.pii.push(field.text.clone());
            }
        }

        // Rule 8 — the CloudEvents attributes are non-empty when the block
        // is present (they are authoritative for a downstream generator).
        if let Some(cloud_events) = &event.cloud_events {
            if cloud_events.r#type.is_empty() {
                local.push(
                    Diagnostic::error(
                        format!(
                            "cloudEvents type on event '{}' must not be empty",
                            event.name.text
                        ),
                        Some(cloud_events.span),
                    )
                    .numbered(E_EMPTY_CLOUDEVENTS_ATTRIBUTE)
                    .with_help("the CloudEvents spec requires a non-empty type"),
                );
            }
            if cloud_events.source.is_empty() {
                local.push(
                    Diagnostic::error(
                        format!(
                            "cloudEvents source on event '{}' must not be empty",
                            event.name.text
                        ),
                        Some(cloud_events.span),
                    )
                    .numbered(E_EMPTY_CLOUDEVENTS_ATTRIBUTE)
                    .with_help("the CloudEvents spec requires a non-empty source"),
                );
            }
            event_out.cloud_events = Some(CloudEventsAttributes {
                r#type: cloud_events.r#type.clone(),
                source: cloud_events.source.clone(),
                subject: cloud_events.subject.clone(),
            });
        }
        model.events.push(event_out);
    }

    // Mappings (pherolang#462): `publish X as Y { ... }` — both events
    // declared here (E0651), one acyclic step per integration event
    // (E0652), every field of Y bound once (explicit or same-named, E0653),
    // each binding typed over X's fields (E0654).
    lower_mappings(ast, source, domains, &mut model, &mut local);

    // Channels: unique names, every `publishes` entry naming a declared
    // event.
    let mut channel_names: Vec<(String, Span)> = Vec::new();
    for channel in &ast.channels {
        // Rule e — channel names are unique within the file.
        engine_common::register_unique_declared(
            &mut channel_names,
            E_DUPLICATE_CONTRACT_NAME,
            &channel.name.text,
            channel.name.span,
            "channel",
            &mut local,
        );

        let mut channel_out = ChannelDef::new(channel.name.text.clone());
        // The channel's `of <scope>` clause rides through verbatim — an
        // opaque topic-template label the driver never validates.
        channel_out.scope = channel.scope.as_ref().map(|scope| scope.text.clone());
        for publishes in &channel.publishes {
            // Rule c — the published event must be declared in this file.
            // The parser recovers a missing event name as an empty name; the
            // syntax error already reported it, so the empty name is skipped
            // here.
            if publishes.event.text.is_empty() {
                continue;
            }
            if !event_names
                .iter()
                .any(|(name, _)| *name == publishes.event.text)
            {
                local.push(
                    Diagnostic::error(
                        format!(
                            "unknown event '{}' on channel '{}'",
                            publishes.event.text, channel.name.text
                        ),
                        Some(publishes.event.span),
                    )
                    .numbered(E_UNKNOWN_CONTRACT_EVENT)
                    .with_help("publishes entries must name events declared in this file")
                    .with_suggestion(
                        &publishes.event.text,
                        event_names.iter().map(|(name, _)| name),
                    ),
                );
            }
            channel_out
                .publishes
                .push(phero_ir::events::EventPublication {
                    event: publishes.event.text.clone(),
                });
        }
        model.channels.push(channel_out);
    }

    // Subscriptions: unique names, a non-empty event list and consumer,
    // every subscribed event declared in this file, a `when` filter that
    // types boolean against EVERY subscribed event, and a delivery policy
    // whose mode, numbers, and dead-letter channel validate.
    let mut subscription_names: Vec<(String, Span)> = Vec::new();

    // The synthetic per-event universe for `when` filters (the `.cmmn`
    // discipline): the imported domains' classes merge first, then each
    // subscribed event inserts a synthetic class whose features are its
    // payload fields — the expression's implicit `self` — so a bare field
    // name refers to the event being filtered. `insert_class` replaces the
    // previous entry, so one universe serves every event.
    let mut types = engine_common::union_types(domains);
    // Dedupes the guard lint across the per-event universes: the same
    // comparison at the same filter span is one warning, not one per
    // subscribed event.
    let mut seen_lints: std::collections::BTreeSet<(usize, String)> =
        std::collections::BTreeSet::new();

    for subscription in &ast.subscriptions {
        // Rule e — subscription names are unique within the file.
        engine_common::register_unique_declared(
            &mut subscription_names,
            E_DUPLICATE_CONTRACT_NAME,
            &subscription.name.text,
            subscription.name.span,
            "subscription",
            &mut local,
        );

        // Rule f — an empty event list or consumer is an error. The empty
        // event list is reachable from clean syntax (`events [ ]`); the
        // empty consumer is only reachable through parser recovery, whose
        // syntax error fires alongside this one (both name the subscription,
        // so the pairing is deterministic).
        if subscription.events.is_empty() {
            local.push(
                Diagnostic::error(
                    format!(
                        "subscription '{}' subscribes to no events",
                        subscription.name.text
                    ),
                    Some(subscription.span),
                )
                .numbered(E_EMPTY_SUBSCRIPTION)
                .with_help("add at least one event to the `events [...]` list"),
            );
        }
        if subscription.consumer.text.is_empty() {
            local.push(
                Diagnostic::error(
                    format!(
                        "subscription '{}' names an empty consumer",
                        subscription.name.text
                    ),
                    Some(subscription.span),
                )
                .numbered(E_EMPTY_SUBSCRIPTION)
                .with_help("add a `consumer <name>` clause to the subscription body"),
            );
        }

        let mut subscription_out =
            phero_ir::events::SubscriptionDef::new(subscription.name.text.clone());
        for event in &subscription.events {
            // Rule d — every subscribed event must be declared in this file.
            if !event_names.iter().any(|(name, _)| *name == event.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "unknown event '{}' in subscription '{}'",
                            event.text, subscription.name.text
                        ),
                        Some(event.span),
                    )
                    .numbered(E_UNKNOWN_CONTRACT_EVENT)
                    .with_help("subscriptions must reference events declared in this file")
                    .with_suggestion(&event.text, event_names.iter().map(|(name, _)| name)),
                );
            }
            subscription_out.events.push(event.text.clone());
        }
        subscription_out.consumer = subscription.consumer.text.clone();
        // The subscription's `scope <name>` binding rides through verbatim
        // — an opaque slice label the driver never validates.
        subscription_out.scope = subscription.scope.as_ref().map(|scope| scope.text.clone());

        // Rule 13 — the `when` filter parses and types `boolean` against
        // EVERY subscribed event: a filter is a routing decision per event,
        // so a field absent from any listed event is an error by design.
        // Parse errors leave the filter out of the artifact; type errors
        // still lower the verbatim interior (the `.cmmn` precedent) — the
        // artifact drops on any error either way.
        if let Some(when_span) = subscription.when {
            // The span covers the raw parens; slice strictly inside (the
            // `when`-condition convention).
            let interior = when_interior(source, when_span).to_string();
            // The parse-error pass: one diagnostic per parse error, help
            // naming the subscription.
            let parse_wording = ConditionWording {
                parse_errors: ParseErrorPolicy::Emit,
                invalid_code: E_INVALID_CONDITION,
                boolean_code: E_NON_BOOLEAN_CONDITION,
                parse_prefix: "invalid when filter: ".to_string(),
                type_errors_raw: true,
                boolean_prefix: String::new(),
                lint: LintWording::Skip,
                parse_help: Some(format!(
                    "in the `when` of subscription '{}'",
                    subscription.name.text
                )),
                typed_help: None,
            };
            let outcome = check_condition(
                &interior,
                ConditionSpanning::Fixed(when_span),
                parse_wording,
                None,
                None,
                &mut local,
            );
            if outcome.triage != ConditionTriage::Unparsed {
                for event_name in &subscription_out.events {
                    // Unknown events were diagnosed above; typing skips
                    // them (their payload shape is unknown).
                    let Some(event_def) =
                        model.events.iter().find(|event| &event.name == event_name)
                    else {
                        continue;
                    };
                    let features = event_def
                        .fields
                        .iter()
                        .map(|field| {
                            phero_ir::Feature::new(
                                field.name.clone(),
                                phero_ir::FeatureKind::Attribute,
                                field.ty.clone(),
                                phero_ir::Multiplicity::REQUIRED,
                            )
                        })
                        .collect();
                    types.insert_class("", event_name, Vec::new(), features, Vec::new());
                    let checker =
                        phero_expr::TypeChecker::new(types.clone()).with_self("", event_name);
                    let where_help = format!(
                        "in the `when` of subscription '{}' against event '{}'",
                        subscription.name.text, event_name
                    );
                    let wording = ConditionWording {
                        // The parse errors were emitted above; the
                        // recovered expression still types per event.
                        parse_errors: ParseErrorPolicy::ReportedElsewhere,
                        invalid_code: E_INVALID_CONDITION,
                        boolean_code: E_NON_BOOLEAN_CONDITION,
                        parse_prefix: String::new(),
                        type_errors_raw: true,
                        boolean_prefix: "when filter ".to_string(),
                        lint: LintWording::Suffixed(format!(
                            " (in the `when` of subscription '{}')",
                            subscription.name.text
                        )),
                        parse_help: None,
                        typed_help: Some(where_help),
                    };
                    let outcome = check_condition(
                        &interior,
                        ConditionSpanning::Fixed(when_span),
                        wording,
                        Some(checker),
                        None,
                        &mut local,
                    );
                    // The use-based guard lint (issue #142), deduped
                    // across the per-event universes: the same comparison
                    // against every listed event is one warning.
                    for lint in outcome.lints {
                        if seen_lints.insert((when_span.start, lint.message.clone())) {
                            local.push(lint);
                        }
                    }
                }
                // Only a successfully parsed filter lowers into the
                // artifact (the `.cmmn` precedent: parse errors leave
                // nothing to carry).
                subscription_out.when = Some(interior);
            }
        }

        // Rule 10–12 — the delivery policy: the mode is one of the three
        // vocabulary words, the tuning knobs are positive, and the
        // dead-letter channel is declared in this file.
        if let Some(delivery) = &subscription.delivery {
            let mut policy = phero_ir::events::DeliveryPolicy::new(DeliveryMode::AtLeastOnce);
            if let Some(mode) = &delivery.mode {
                match DELIVERY_MODES.iter().find(|word| **word == mode.text) {
                    Some(word) => {
                        policy.mode = match *word {
                            "at_most_once" => DeliveryMode::AtMostOnce,
                            "effectively_once" => DeliveryMode::EffectivelyOnce,
                            _ => DeliveryMode::AtLeastOnce,
                        };
                    }
                    None => {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "unknown delivery mode '{}' on subscription '{}'",
                                    mode.text, subscription.name.text
                                ),
                                Some(mode.span),
                            )
                            .numbered(E_INVALID_DELIVERY)
                            .with_help(format!(
                                "delivery modes are {}",
                                DELIVERY_MODES
                                    .iter()
                                    .map(|word| format!("`{word}`"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ))
                            .with_suggestion(&mode.text, DELIVERY_MODES),
                        );
                    }
                }
            }
            for (value, entry) in [
                (delivery.max_attempts, "maxAttempts"),
                (delivery.backoff_seconds, "backoffSeconds"),
                (delivery.timeout_seconds, "timeoutSeconds"),
            ] {
                if let Some(value) = value {
                    if value <= 0 {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "'{entry}' on subscription '{}' must be positive",
                                    subscription.name.text
                                ),
                                Some(delivery.span),
                            )
                            .numbered(E_INVALID_DELIVERY)
                            .with_help("a delivery tuning knob must be greater than zero"),
                        );
                    }
                }
            }
            if let Some(value) = delivery.max_attempts {
                policy.max_attempts = Some(value.max(0) as u32);
            }
            if let Some(value) = delivery.backoff_seconds {
                policy.backoff_seconds = Some(value.max(0) as u32);
            }
            if let Some(value) = delivery.timeout_seconds {
                policy.timeout_seconds = Some(value.max(0) as u32);
            }
            if let Some(dead_letter) = &delivery.dead_letter {
                if channel_names
                    .iter()
                    .any(|(name, _)| *name == dead_letter.text)
                {
                    policy.dead_letter = Some(dead_letter.text.clone());
                } else {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "unknown dead-letter channel '{}' on subscription '{}'",
                                dead_letter.text, subscription.name.text
                            ),
                            Some(dead_letter.span),
                        )
                        .numbered(E_INVALID_DELIVERY)
                        .with_help("the dead-letter channel must be declared in this file")
                        .with_suggestion(
                            &dead_letter.text,
                            channel_names.iter().map(|(name, _)| name),
                        ),
                    );
                }
            }
            subscription_out.delivery = Some(policy);
        }

        model.subscriptions.push(subscription_out);
    }

    // Rule 19 (pherolang#462) — a mapped domain event is internal: no
    // channel publishes it and no subscription names it (E0655).
    for channel in &ast.channels {
        for publishes in &channel.publishes {
            if let Some(to) = model.published_as(&publishes.event.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_INTERNAL_EVENT_PUBLISHED} event '{}' is internal (published as \
                             '{to}') and cannot be published on channel '{}'",
                            publishes.event.text, channel.name.text
                        ),
                        Some(publishes.event.span),
                    )
                    .with_help(format!("publish the integration event: `publishes {to};`")),
                );
            }
        }
    }
    for subscription in &ast.subscriptions {
        for event in &subscription.events {
            if let Some(to) = model.published_as(&event.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_INTERNAL_EVENT_PUBLISHED} event '{}' is internal (published as \
                             '{to}') and cannot be subscribed by '{}'",
                            event.text, subscription.name.text
                        ),
                        Some(event.span),
                    )
                    .with_help(format!("subscribe to the integration event '{to}'")),
                );
            }
        }
    }

    pipeline::engine_finish(path, local, diags, model)
}

/// Lowers and validates the file's `publish X as Y { ... }` mappings
/// (pherolang#462, rules 15–18), after the events lowered.
fn lower_mappings(
    ast: &dsl::EvtFile,
    source: &str,
    domains: &[DomainUnit],
    model: &mut EventModel,
    local: &mut Vec<Diagnostic>,
) {
    let mut types = engine_common::union_types(domains);
    let mut sources: Vec<&str> = Vec::new();
    let mut targets: Vec<&str> = Vec::new();
    let all_from: Vec<&str> = ast.mappings.iter().map(|m| m.from.text.as_str()).collect();
    let all_to: Vec<&str> = ast.mappings.iter().map(|m| m.to.text.as_str()).collect();
    for mapping in &ast.mappings {
        let (from, to) = (mapping.from.text.as_str(), mapping.to.text.as_str());
        if from.is_empty() || to.is_empty() {
            continue; // parser recovery; the syntax error fired
        }
        // Rule 15 — both events are declared in this file.
        let mut known = true;
        for name in [&mapping.from, &mapping.to] {
            if !model.events.iter().any(|event| event.name == name.text) {
                let declared: std::collections::BTreeSet<String> = model
                    .events
                    .iter()
                    .map(|event| event.name.clone())
                    .collect();
                let diagnostic = Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_MAPPING_EVENT} unknown event '{}' in publish mapping",
                        name.text
                    ),
                    Some(name.span),
                )
                .with_suggestion(&name.text, &declared);
                local.push(diagnostic);
                known = false;
            }
        }
        if !known {
            continue;
        }
        // Rule 16 — one acyclic step: X ≠ Y, one source per integration
        // event, and no event on both sides of the file's mappings.
        let invalid = if from == to {
            Some("an event cannot be published as itself".to_string())
        } else if targets.contains(&to) {
            Some(format!(
                "'{to}' is already the integration event of another mapping"
            ))
        } else if sources.contains(&from) {
            Some(format!(
                "'{from}' is already published as another integration event"
            ))
        } else if all_to.contains(&from) {
            Some(format!(
                "'{from}' is itself an integration event; map from its domain event"
            ))
        } else if all_from.contains(&to) {
            Some(format!(
                "'{to}' is itself mapped onward; publish the final integration event"
            ))
        } else {
            None
        };
        if let Some(reason) = invalid {
            local.push(
                Diagnostic::error(
                    format!("{E_INVALID_MAPPING} event '{to}' cannot be published from '{from}'"),
                    Some(mapping.span),
                )
                .with_help(reason),
            );
            continue;
        }
        sources.push(from);
        targets.push(to);

        let from_def = model
            .events
            .iter()
            .find(|event| event.name == from)
            .cloned();
        let to_def = model.events.iter().find(|event| event.name == to).cloned();
        let (Some(from_def), Some(to_def)) = (from_def, to_def) else {
            continue;
        };
        // The domain event's payload is the expression's implicit `self`
        // (the rule-13 synthetic per-event class).
        let features = from_def
            .fields
            .iter()
            .map(|field| {
                phero_ir::Feature::new(
                    field.name.clone(),
                    phero_ir::FeatureKind::Attribute,
                    field.ty.clone(),
                    phero_ir::Multiplicity::REQUIRED,
                )
            })
            .collect();
        types.insert_class("", from, Vec::new(), features, Vec::new());

        let mut explicit: Vec<(String, String)> = Vec::new();
        for binding in &mapping.bindings {
            let field = binding.field.text.as_str();
            // Rule 17 — a binding names a field of the integration event,
            // once.
            let Some(target_field) = to_def.fields.iter().find(|f| f.name == field) else {
                let declared: std::collections::BTreeSet<String> =
                    to_def.fields.iter().map(|f| f.name.clone()).collect();
                let help = format!("event '{to}' declares no field '{field}'");
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_MAPPING_FIELD} publish '{from}' as '{to}' binds unknown field \
                             '{field}'"
                        ),
                        Some(binding.field.span),
                    )
                    .with_help(help)
                    .with_suggestion(field, &declared),
                );
                continue;
            };
            if explicit.iter().any(|(bound, _)| bound == field) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_MAPPING_FIELD} publish '{from}' as '{to}' binds field '{field}' \
                             twice"
                        ),
                        Some(binding.field.span),
                    )
                    .with_help("remove the duplicate binding"),
                );
                continue;
            }
            let end = binding.expr.end.min(source.len());
            let text = &source[binding.expr.start.min(end)..end];
            let leading = text.len() - text.trim_start().len();
            let trimmed = text.trim();
            // Rule 18 — the expression types over the domain event's
            // fields, to the integration field's type.
            type_mapping_binding(
                trimmed,
                binding.expr.start + leading,
                binding.expr,
                (from, to, field),
                &target_field.ty,
                &types,
                local,
            );
            explicit.push((field.to_string(), trimmed.to_string()));
        }

        let mut out = phero_ir::events::EventMapping {
            from: from.to_string(),
            to: to.to_string(),
            bindings: Vec::new(),
        };
        for field in &to_def.fields {
            if let Some((_, expr)) = explicit.iter().find(|(bound, _)| *bound == field.name) {
                out.bindings.push(phero_ir::events::MappingBinding {
                    field: field.name.clone(),
                    expr: expr.clone(),
                });
                continue;
            }
            // The implicit completion: a same-named domain field of the
            // same type.
            match from_def.fields.iter().find(|f| f.name == field.name) {
                Some(source_field) if source_field.ty == field.ty => {
                    out.bindings.push(phero_ir::events::MappingBinding {
                        field: field.name.clone(),
                        expr: field.name.clone(),
                    });
                }
                Some(_) => local.push(
                    Diagnostic::error(
                        format!(
                            "{E_MAPPING_BINDING_TYPE} publish '{from}' as '{to}': field '{}' \
                             has a different type in '{from}'",
                            field.name
                        ),
                        Some(mapping.to.span),
                    )
                    .with_help(format!(
                        "bind it explicitly: `{} = <expression>;`",
                        field.name
                    )),
                ),
                None => local.push(
                    Diagnostic::error(
                        format!(
                            "{E_MAPPING_FIELD} publish '{from}' as '{to}' leaves field '{}' \
                             unbound",
                            field.name
                        ),
                        Some(mapping.to.span),
                    )
                    .with_help(format!(
                        "bind it in the mapping block: `{} = <expression>;`",
                        field.name
                    )),
                ),
            }
        }
        model.mappings.push(out);
    }
}

/// Types one mapping binding's expression over the domain event's fields
/// (the synthetic class `from` in `types`), checking it against the
/// integration field's type (E0654). Errors land inside the expression.
fn type_mapping_binding(
    text: &str,
    origin: usize,
    span: Span,
    (from, to, field): (&str, &str, &str),
    expected: &phero_ir::TypeRef,
    types: &phero_expr::DomainTypes,
    local: &mut Vec<Diagnostic>,
) {
    let cap = span.end;
    let rebase = |relative: phero_expr::ast::Span| -> Span {
        let start = (origin + relative.start).min(cap);
        let end = (origin + relative.end).min(cap).max(start);
        (start..end).into()
    };
    let label = format!("publish '{from}' as '{to}': binding for '{field}'");
    let parsed = phero_expr::parse(text);
    if !parsed.errors.is_empty() {
        for error in &parsed.errors {
            local.push(
                Diagnostic::error(
                    format!("{label}: {}", error.message),
                    Some(rebase(error.span)),
                )
                .numbered(E_MAPPING_BINDING_TYPE),
            );
        }
        return;
    }
    let Some(ast) = parsed.ast else {
        return;
    };
    let checker = phero_expr::TypeChecker::new(types.clone()).with_self("", from);
    match checker.type_of(&ast) {
        Ok(found) => {
            let expected = phero_expr::Ty::from_type_ref(expected);
            if found != expected {
                local.push(
                    Diagnostic::error(
                        format!("{label} expects {expected}, found {found}"),
                        Some(span),
                    )
                    .numbered(E_MAPPING_BINDING_TYPE),
                );
            }
        }
        Err(errors) => {
            for error in errors {
                local.push(
                    Diagnostic::error(
                        format!("{label}: {}", error.message),
                        Some(rebase(error.span)),
                    )
                    .numbered(E_MAPPING_BINDING_TYPE)
                    .with_rename(error.rename),
                );
            }
        }
    }
}
