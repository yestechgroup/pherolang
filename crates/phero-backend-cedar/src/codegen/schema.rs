//! The Cedar JSON schema emitter: one entity type per actor and per
//! capability class, one action per capability with its reachable
//! principals.
use std::collections::BTreeSet;

use super::delegation::{data_backed, has_membership, MEMBER_ATTRIBUTE};
use super::mapping::{capability_class, primitive_cedar_type, CedarType};
use super::policy::never_both_pairs;
use super::reach::reaches_capability;
use phero_backend_common::canonical_key_order;
use phero_ir::{ActorsDef, Model};

/// `true` if a grant entry emitted as a policy (not a verbatim splice) on
/// `capability` is restricted to one session kind — the policy then reads
/// `context.sessionKind`. Delegation entries emit no policy, so they never
/// count.
fn session_restricted(actors: &ActorsDef, capability: &str) -> bool {
    actors.grants.iter().any(|grant| {
        grant.entries.iter().any(|entry| {
            entry.cedar.is_none() && entry.capability == capability && !entry.session_kind.is_any()
        })
    })
}

/// The schema of the `performed` context attribute: the capability names
/// the principal already exercised (on the resource, or in the case).
pub(super) fn performed_schema() -> serde_json::Value {
    serde_json::json!({"type": "Set", "element": {"type": "String"}})
}

/// Builds the Cedar JSON schema for one actors block; `blocks` is every
/// block of the artifact (`member of` pools across them).
pub(super) fn schema_json(
    actors: &ActorsDef,
    blocks: &[ActorsDef],
    model: &Model,
) -> anyhow::Result<String> {
    let namespace = &actors.name;
    let backed = data_backed(actors, model)?;
    let mut entity_types = serde_json::Map::new();
    for actor in &actors.actors {
        let mut definition = serde_json::Map::new();
        if let Some(parent) = &actor.extends {
            definition.insert(
                "memberOfTypes".to_string(),
                serde_json::json!([format!("{namespace}::{parent}")]),
            );
        }
        // pherolang#501: an actor holding a `member of` instance (its own or
        // an ancestor's) carries its id as `member`, the grantee side of a
        // data-backed delegation.
        if has_membership(blocks, &actor.name) {
            definition.insert(
                "shape".to_string(),
                serde_json::json!({
                    "type": "Record",
                    "attributes": {MEMBER_ATTRIBUTE: CedarType::String.schema()},
                }),
            );
        }
        entity_types.insert(actor.name.clone(), serde_json::Value::Object(definition));
    }
    let mut seen_classes = BTreeSet::new();
    for capability in &actors.capabilities {
        let class = capability_class(actors, model, &capability.name)?;
        if !seen_classes.insert(class.name.clone()) {
            continue;
        }
        let mut attributes = serde_json::Map::new();
        for feature in &class.features {
            if let Some(cedar_type) = primitive_cedar_type(feature) {
                attributes.insert(feature.name.clone(), cedar_type.schema());
            }
        }
        // pherolang#501: a class a data-backed delegation reaches carries
        // its tenant reference as the referenced instance's id.
        for binding in backed.iter().flat_map(|backed| &backed.via.tenants) {
            let bound = capability_class(actors, model, &binding.capability)?;
            if bound.name == class.name {
                attributes.insert(binding.feature.clone(), CedarType::String.schema());
            }
        }
        entity_types.insert(
            class.name.clone(),
            serde_json::json!({
                "shape": {
                    "type": "Record",
                    "attributes": attributes,
                }
            }),
        );
    }
    let mut actions = serde_json::Map::new();
    for capability in &actors.capabilities {
        let class = capability_class(actors, model, &capability.name)?;
        let principals: Vec<String> = actors
            .actors
            .iter()
            .filter(|actor| reaches_capability(actors, &actor.name, &capability.name))
            .map(|actor| format!("{namespace}::{}", actor.name))
            .collect();
        let mut context = serde_json::Map::new();
        // pherolang#469: an action with a session-restricted grant entry
        // reads `context.sessionKind`, so the host must supply it — a
        // required attribute keeps strict validation sound. Actions with
        // only `any` entries keep an empty context, byte-identical.
        if session_restricted(actors, &capability.name) {
            context.insert(
                "sessionKind".to_string(),
                serde_json::json!({"type": "String"}),
            );
        }
        // pherolang#468: an action guarded by a `never_both` forbid reads
        // the host-supplied history `context.performed`.
        if actors.never_both.iter().any(|group| {
            never_both_pairs(actors, &group.capabilities)
                .iter()
                .any(|(_, guarded)| *guarded == capability.name)
        }) {
            context.insert("performed".to_string(), performed_schema());
        }
        // pherolang#501: an action a data-backed delegation permits reads
        // the host-supplied grant records. `context.delegations` and each
        // delegation's record are optional (present only when the host
        // found a matching grant), and so is `context.today`, declared once
        // a `while` condition reads it: the policies test them with `has`,
        // so a request without them is denied the delegated permits only.
        let delegating: Vec<_> = backed
            .iter()
            .filter(|backed| backed.permits(&capability.name))
            .collect();
        if !delegating.is_empty() {
            let mut records = serde_json::Map::new();
            for backed in &delegating {
                let mut attributes = serde_json::Map::new();
                for (name, cedar_type) in backed.record_attributes() {
                    attributes.insert(name, cedar_type.schema());
                }
                records.insert(
                    backed.delegation.name.clone(),
                    serde_json::json!({
                        "type": "Record",
                        "required": false,
                        "attributes": attributes,
                    }),
                );
            }
            context.insert(
                "delegations".to_string(),
                serde_json::json!({"type": "Record", "required": false, "attributes": records}),
            );
            if delegating
                .iter()
                .any(|backed| backed.while_.as_ref().is_some_and(|w| w.reads_today))
            {
                let mut today = CedarType::DateTime.schema();
                today["required"] = serde_json::Value::Bool(false);
                context.insert("today".to_string(), today);
            }
        }
        actions.insert(
            capability.name.clone(),
            serde_json::json!({
                "appliesTo": {
                    "principalTypes": principals,
                    "resourceTypes": [format!("{namespace}::{}", class.name)],
                    "context": {
                        "type": "Record",
                        "attributes": context,
                    },
                }
            }),
        );
    }
    let mut namespace_document = serde_json::Map::new();
    namespace_document.insert(
        "entityTypes".to_string(),
        serde_json::Value::Object(entity_types),
    );
    namespace_document.insert("actions".to_string(), serde_json::Value::Object(actions));
    let mut root = serde_json::Map::new();
    root.insert(
        namespace.clone(),
        serde_json::Value::Object(namespace_document),
    );
    Ok(serde_json::to_string_pretty(&canonical_key_order(
        serde_json::Value::Object(root),
    ))?)
}
