//! The case layer (pherolang#468): Cedar policies and schema for the verbs
//! a case host authorizes — starting, reading, claiming, completing, and
//! planning — in the `Cases` namespace, over the actor types the actor
//! blocks already declare. Contract: `docs/CEDAR.md#the-case-layer`.
use std::collections::{BTreeMap, BTreeSet};

use super::condition::cedar_string_literal;
use super::policy::{never_both_pairs, session_kind_literal};
use super::reach::actors_inheriting;
use super::schema::performed_schema;
use phero_backend_common::canonical_key_order;
use phero_ir::cmmn::{CaseDef, CmmnModel, PlanItem, PlanItemKind, PlanningMode};
use phero_ir::ddd::CapabilityRef;
use phero_ir::{ActorModel, ActorsDef, GrantEffect, SessionKind};

/// The namespace of the case layer.
const NAMESPACE: &str = "Cases";

/// The case-layer verbs, in schema order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Verb {
    StartCase,
    ReadCase,
    ClaimTask,
    CompleteTask,
    PlanItem,
}

impl Verb {
    const ALL: [Verb; 5] = [
        Verb::StartCase,
        Verb::ReadCase,
        Verb::ClaimTask,
        Verb::CompleteTask,
        Verb::PlanItem,
    ];

    fn name(self) -> &'static str {
        match self {
            Verb::StartCase => "StartCase",
            Verb::ReadCase => "ReadCase",
            Verb::ClaimTask => "ClaimTask",
            Verb::CompleteTask => "CompleteTask",
            Verb::PlanItem => "PlanItem",
        }
    }

    /// The entity type the verb acts on.
    fn resource(self) -> &'static str {
        match self {
            Verb::StartCase | Verb::ReadCase => "Case",
            Verb::ClaimTask | Verb::CompleteTask | Verb::PlanItem => "PlanItem",
        }
    }
}

/// One grant entry's authority over a capability, per holding actor type.
struct Holder {
    /// The qualified principal type, `<Block>::<Actor>`.
    principal: String,
    effect: GrantEffect,
    session_kind: SessionKind,
}

/// The policy set and schema facts accumulated while emitting.
#[derive(Default)]
struct Emitter {
    paragraphs: Vec<String>,
    principals: BTreeMap<Verb, BTreeSet<String>>,
    session_gated: BTreeSet<Verb>,
    performed: BTreeSet<Verb>,
}

impl Emitter {
    /// Emits one policy over `verb`, scoped by `scope` (the definition and
    /// item-name conjuncts), recording the principal type and context use.
    fn policy(
        &mut self,
        effect: GrantEffect,
        principal: &str,
        verb: Verb,
        scope: &str,
        session_kind: SessionKind,
        requires: Option<&str>,
    ) {
        let mut paragraph = String::new();
        if let Some(capability) = requires {
            paragraph.push_str(&format!(
                "@requires({})\n",
                cedar_string_literal(capability)
            ));
        }
        let mut condition = scope.to_string();
        if let Some(kind) = session_kind_literal(session_kind) {
            condition.push_str(&format!(" && context.sessionKind == \"{kind}\""));
            self.session_gated.insert(verb);
        }
        paragraph.push_str(&format!(
            "{effect}(principal is {principal}, action == {NAMESPACE}::Action::\"{verb}\", \
             resource is {NAMESPACE}::{resource}) when {{ {condition} }};",
            effect = effect_word(effect),
            verb = verb.name(),
            resource = verb.resource(),
        ));
        self.principals
            .entry(verb)
            .or_default()
            .insert(principal.to_string());
        self.paragraphs.push(paragraph);
    }

    /// Emits the policies a capability's holders get for `verb`, optionally
    /// restricted to the principal types in `only`.
    fn holder_policies(
        &mut self,
        holders: &[Holder],
        only: Option<&BTreeSet<String>>,
        verb: Verb,
        scope: &str,
        capability: &str,
    ) {
        for holder in holders {
            if only.is_some_and(|only| !only.contains(&holder.principal)) {
                continue;
            }
            self.policy(
                holder.effect,
                &holder.principal,
                verb,
                scope,
                holder.session_kind,
                Some(capability),
            );
        }
    }
}

fn effect_word(effect: GrantEffect) -> &'static str {
    match effect {
        GrantEffect::Permit => "permit",
        GrantEffect::Forbid => "forbid",
    }
}

/// The actor block declaring `capability`: the one its resolved companion
/// names, else the first block declaring it.
fn capability_block<'a>(
    actors: &'a ActorModel,
    capability: &CapabilityRef,
) -> anyhow::Result<&'a ActorsDef> {
    actors
        .blocks
        .iter()
        .filter(|block| {
            capability
                .declared_in
                .as_ref()
                .is_none_or(|declared| *declared == block.name)
        })
        .find(|block| {
            block
                .capabilities
                .iter()
                .any(|candidate| candidate.name == capability.name)
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "capability `{}` is not declared by any provided actors block",
                capability.name
            )
        })
}

/// Every grant entry's authority over `capability`, one [`Holder`] per
/// actor type holding it (the granted actor plus its `extends`
/// descendants), in grant order. Verbatim `cedar` entries never count;
/// delegations are the gateway's (they emit no policy here either).
fn holders(actors: &ActorModel, capability: &CapabilityRef) -> anyhow::Result<Vec<Holder>> {
    let block = capability_block(actors, capability)?;
    let mut holders = Vec::new();
    for grant in &block.grants {
        for entry in &grant.entries {
            if entry.cedar.is_some() || entry.capability != capability.name {
                continue;
            }
            for principal in actors_inheriting(block, &grant.actor) {
                holders.push(Holder {
                    principal: format!("{}::{}", block.name, principal.name),
                    effect: entry.effect,
                    session_kind: entry.session_kind,
                });
            }
        }
    }
    Ok(holders)
}

/// The capability a `requires:` clause names: its resolved companion, else
/// the name as written.
fn required(
    requires: Option<&String>,
    requires_ref: Option<&CapabilityRef>,
) -> Option<CapabilityRef> {
    requires_ref
        .cloned()
        .or_else(|| requires.map(CapabilityRef::new))
}

/// The actor types performing a case role: the bound actor plus its
/// `extends` descendants, in declaration order. `None` when the role is
/// unknown or binds no actor.
fn role_principals(
    actors: &ActorModel,
    case: &CaseDef,
    role: &str,
) -> anyhow::Result<Option<Vec<String>>> {
    let Some(role) = case.roles.iter().find(|candidate| candidate.name == role) else {
        return Ok(None);
    };
    let (actor, declared_in) = match (&role.actor_ref, &role.actor) {
        (Some(actor_ref), _) => (
            actor_ref.name.as_str(),
            Some(actor_ref.declared_in.as_str()),
        ),
        (None, Some(actor)) => (actor.as_str(), None),
        (None, None) => return Ok(None),
    };
    let block = actors
        .blocks
        .iter()
        .filter(|block| declared_in.is_none_or(|declared| declared == block.name))
        .find(|block| block.actors.iter().any(|candidate| candidate.name == actor))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "case `{}`: role `{}` is bound to actor `{actor}`, which no provided \
                 actors block declares",
                case.name,
                role.name
            )
        })?;
    Ok(Some(
        actors_inheriting(block, actor)
            .into_iter()
            .map(|principal| format!("{}::{}", block.name, principal.name))
            .collect(),
    ))
}

/// A human task's performer role, or `None` for every other item (service
/// tasks, decision tasks, milestones, stages, and any later kind).
fn human_performer(item: &PlanItem) -> Option<Option<&str>> {
    if item.decision_task.is_some() {
        return None;
    }
    if let PlanItemKind::Task(task) = &item.kind {
        return Some(task.performer.as_deref());
    }
    None
}

/// Whether the engine (the `System` principal) completes the item: service
/// tasks, decision tasks, and milestones.
fn system_completed(item: &PlanItem) -> bool {
    item.decision_task.is_some()
        || matches!(
            item.kind,
            PlanItemKind::Service(_) | PlanItemKind::Milestone
        )
}

/// The verbs gated by `requires:` on one plan item: claiming and completing
/// a human task, and planning a discretionary item.
fn item_verbs(item: &PlanItem) -> Vec<Verb> {
    let mut verbs = Vec::new();
    if human_performer(item).is_some() {
        verbs.extend([Verb::ClaimTask, Verb::CompleteTask]);
    }
    if item.planning == PlanningMode::Manual {
        verbs.push(Verb::PlanItem);
    }
    verbs
}

/// The `when` scope of a case-level policy.
fn case_scope(case: &CaseDef) -> String {
    format!(
        "resource.definition == {}",
        cedar_string_literal(&case.name)
    )
}

/// The `when` scope of a plan-item policy.
fn item_scope(case: &CaseDef, item: &PlanItem) -> String {
    format!(
        "{} && resource.name == {}",
        case_scope(case),
        cedar_string_literal(&item.name)
    )
}

/// The principals allowed to claim/complete/plan a human or discretionary
/// item: the performer role's actor types gated by the item's `requires:`
/// holders when both are declared, else whichever one is.
fn item_policies(
    emitter: &mut Emitter,
    actors: &ActorModel,
    case: &CaseDef,
    item: &PlanItem,
    verb: Verb,
) -> anyhow::Result<()> {
    let scope = item_scope(case, item);
    let performer = match human_performer(item).flatten() {
        Some(role) => role_principals(actors, case, role)?,
        None => None,
    };
    let capability = required(item.requires.as_ref(), item.requires_ref.as_ref());
    match (performer, capability) {
        (Some(performer), Some(capability)) => {
            let only: BTreeSet<String> = performer.into_iter().collect();
            let holders = holders(actors, &capability)?;
            emitter.holder_policies(&holders, Some(&only), verb, &scope, &capability.name);
        }
        (Some(performer), None) => {
            for principal in performer {
                emitter.policy(
                    GrantEffect::Permit,
                    &principal,
                    verb,
                    &scope,
                    SessionKind::Any,
                    None,
                );
            }
        }
        (None, Some(capability)) => {
            let holders = holders(actors, &capability)?;
            emitter.holder_policies(&holders, None, verb, &scope, &capability.name);
        }
        (None, None) => emitter.paragraphs.push(format!(
            "// {verb} {case}.{item}: no performer and no `requires:` — no principal \
             (default-deny)",
            verb = verb.name(),
            case = case.name,
            item = item.name,
        )),
    }
    Ok(())
}

/// Emits one case's policies into `emitter`.
fn case_policies(emitter: &mut Emitter, actors: &ActorModel, case: &CaseDef) -> anyhow::Result<()> {
    emitter.paragraphs.push(format!("// case {}", case.name));
    let scope = case_scope(case);

    // StartCase: the holders of the case's `requires:` capability.
    match required(case.requires.as_ref(), case.requires_ref.as_ref()) {
        Some(capability) => {
            let holders = holders(actors, &capability)?;
            emitter.holder_policies(&holders, None, Verb::StartCase, &scope, &capability.name);
        }
        None => emitter.paragraphs.push(format!(
            "// StartCase {}: no `requires:` — no principal (default-deny)",
            case.name
        )),
    }

    // ReadCase: the actor types of every bound role, once each.
    let mut readers = Vec::new();
    for role in &case.roles {
        for principal in role_principals(actors, case, &role.name)?.unwrap_or_default() {
            if !readers.contains(&principal) {
                readers.push(principal);
            }
        }
    }
    for principal in readers {
        emitter.policy(
            GrantEffect::Permit,
            &principal,
            Verb::ReadCase,
            &scope,
            SessionKind::Any,
            None,
        );
    }

    // Plan items: human work by performers/holders, automated completion
    // by the `System` principal.
    for item in &case.plan_items {
        for verb in item_verbs(item) {
            item_policies(emitter, actors, case, item, verb)?;
        }
        if system_completed(item) {
            emitter.policy(
                GrantEffect::Permit,
                &format!("{NAMESPACE}::System"),
                Verb::CompleteTask,
                &item_scope(case, item),
                SessionKind::Any,
                None,
            );
        }
    }

    // never_both, per case: a principal who exercised one side may not
    // perform the case work requiring the other.
    for block in &actors.blocks {
        for group in &block.never_both {
            for (performed, guarded) in never_both_pairs(block, &group.capabilities) {
                let names = |capability: &CapabilityRef| {
                    capability.name == guarded
                        && capability
                            .declared_in
                            .as_ref()
                            .is_none_or(|declared| *declared == block.name)
                };
                let mut guards: Vec<(Verb, String)> = Vec::new();
                if required(case.requires.as_ref(), case.requires_ref.as_ref())
                    .is_some_and(|capability| names(&capability))
                {
                    guards.push((Verb::StartCase, scope.clone()));
                }
                for item in &case.plan_items {
                    if required(item.requires.as_ref(), item.requires_ref.as_ref())
                        .is_some_and(|capability| names(&capability))
                    {
                        for verb in item_verbs(item) {
                            guards.push((verb, item_scope(case, item)));
                        }
                    }
                }
                for (verb, scope) in guards {
                    if !emitter.principals.contains_key(&verb) {
                        continue;
                    }
                    emitter.performed.insert(verb);
                    emitter.paragraphs.push(format!(
                        "forbid(principal, action == {NAMESPACE}::Action::\"{verb}\", \
                         resource is {NAMESPACE}::{resource}) when {{ {scope} && \
                         context.performed.contains({performed}) }};",
                        verb = verb.name(),
                        resource = verb.resource(),
                        performed = cedar_string_literal(performed),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The case layer for `cases`, authorized against `actors`: `Cases.cedar`
/// and `Cases.cedarschema.json`. An artifact without cases yields an empty
/// map. The schema names actor types of the actor blocks' namespaces, so it
/// loads together with their `<Block>.cedarschema.json` fragments.
pub fn generate_cases(
    actors: &ActorModel,
    cases: &CmmnModel,
) -> anyhow::Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    if cases.cases.is_empty() {
        return Ok(files);
    }
    let mut emitter = Emitter {
        paragraphs: vec![
            "// generated by pherolang from the case layer — do not edit\n\
             // default-deny: anything not permitted is forbidden"
                .to_string(),
        ],
        ..Emitter::default()
    };
    for case in &cases.cases {
        case_policies(&mut emitter, actors, case)?;
    }
    let mut policies = emitter.paragraphs.join("\n\n");
    policies.push('\n');
    files.insert(format!("{NAMESPACE}.cedar"), policies);
    files.insert(format!("{NAMESPACE}.cedarschema.json"), schema(&emitter)?);
    Ok(files)
}

/// The `Cases` namespace schema: `Case`, `PlanItem in [Case]`, `System`,
/// and the five verbs with the principal types and context their policies
/// use.
fn schema(emitter: &Emitter) -> anyhow::Result<String> {
    let string = serde_json::json!({"type": "String"});
    let entity_types = serde_json::json!({
        "Case": {
            "shape": {
                "type": "Record",
                "attributes": {"definition": string},
            }
        },
        "PlanItem": {
            "memberOfTypes": ["Case"],
            "shape": {
                "type": "Record",
                "attributes": {"definition": string, "name": string, "kind": string},
            }
        },
        "System": {},
    });
    let mut actions = serde_json::Map::new();
    for verb in Verb::ALL {
        let principals: Vec<&String> = emitter
            .principals
            .get(&verb)
            .map(|principals| principals.iter().collect())
            .unwrap_or_default();
        let mut context = serde_json::Map::new();
        if emitter.session_gated.contains(&verb) {
            context.insert("sessionKind".to_string(), string.clone());
        }
        if emitter.performed.contains(&verb) {
            context.insert("performed".to_string(), performed_schema());
        }
        actions.insert(
            verb.name().to_string(),
            serde_json::json!({
                "appliesTo": {
                    "principalTypes": principals,
                    "resourceTypes": [format!("{NAMESPACE}::{}", verb.resource())],
                    "context": {"type": "Record", "attributes": context},
                }
            }),
        );
    }
    let root = serde_json::json!({
        NAMESPACE: {"entityTypes": entity_types, "actions": actions}
    });
    Ok(serde_json::to_string_pretty(&canonical_key_order(root))?)
}
