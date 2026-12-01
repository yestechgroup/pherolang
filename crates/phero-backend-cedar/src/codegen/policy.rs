//! The Cedar policy-set emitter: one policy paragraph per grant-entry
//! authority (with obligations joined into one annotation, session kinds
//! gated on `context.sessionKind`, and delegation/never_both evidence as
//! comments).
use super::banner;
use super::condition::{cedar_string_literal, condition_text};
use super::mapping::capability_class;
use super::reach::actors_inheriting;
use phero_ir::{ActorsDef, GrantEffect, Model, SessionKind};

/// The session-kind gate (pherolang#469, superseding the v1 refusal of
/// pherolang#181 part B): the Cedar string a `human`/`agent` entry requires
/// `context.sessionKind` to equal, or `None` for the default `any`. The
/// host supplies `context.sessionKind` on every request for an action that
/// carries a restricted entry; the schema declares the attribute required
/// on exactly those actions.
pub(super) fn session_kind_literal(kind: SessionKind) -> Option<&'static str> {
    match kind {
        SessionKind::Any => None,
        SessionKind::Human => Some("human"),
        SessionKind::Agent => Some("agent"),
    }
}

/// The `when { ... }` clause (with its leading space) joining an entry's
/// session-kind gate and its rendered condition, or the empty string when
/// the entry has neither. An `any` entry renders exactly as before the
/// gate existed.
pub(super) fn when_clause(kind: SessionKind, condition: Option<&str>) -> String {
    match (session_kind_literal(kind), condition) {
        (None, None) => String::new(),
        (None, Some(condition)) => format!(" when {{ {condition} }}"),
        (Some(kind), None) => format!(" when {{ context.sessionKind == \"{kind}\" }}"),
        (Some(kind), Some(condition)) => {
            format!(" when {{ context.sessionKind == \"{kind}\" && ({condition}) }}")
        }
    }
}

/// Builds the policy set for one actors block: banner, then one paragraph
/// per grant entry (effect policy or verbatim cedar splice) in IR order,
/// then one evidence comment per `never_both` group, then one evidence
/// comment per delegation in IR order. Ends with exactly one newline.
pub(super) fn policy_set(actors: &ActorsDef, model: &Model) -> anyhow::Result<String> {
    let namespace = &actors.name;
    let mut paragraphs = vec![banner(namespace)];
    for grant in &actors.grants {
        for entry in &grant.entries {
            match &entry.cedar {
                Some(text) => paragraphs.push(text.clone()),
                None => {
                    let class = capability_class(actors, model, &entry.capability)?;
                    let condition = match &entry.when {
                        Some(when) => Some(condition_text(&entry.capability, class, when)?),
                        None => None,
                    };
                    let when = when_clause(entry.session_kind, condition.as_deref());
                    // Extends confers grant inheritance (the same
                    // effective-permit rule the driver's delegation
                    // containment and `gen tools` use), and Cedar's `is` is
                    // an exact-type match — so every actor type holding the
                    // authority gets its own policy, in declaration order.
                    for principal in actors_inheriting(actors, &grant.actor) {
                        let mut paragraph = String::new();
                        // One `@obligation` annotation per policy: Cedar
                        // annotations carry exactly one string value and
                        // reject duplicate keys, so multiple obligations on
                        // one entry join into a single comma-separated value
                        // (names are identifiers, so no comma can occur).
                        if !entry.obligations.is_empty() {
                            let joined = cedar_string_literal(&entry.obligations.join(","));
                            paragraph.push_str(&format!("@obligation({joined})\n"));
                        }
                        paragraph.push_str(&format!(
                            "{effect}(principal is {namespace}::{actor}, action == \
                             {namespace}::Action::{capability}, resource is \
                             {namespace}::{class}){when};",
                            effect = match entry.effect {
                                GrantEffect::Permit => "permit",
                                GrantEffect::Forbid => "forbid",
                            },
                            actor = principal.name,
                            capability = cedar_string_literal(&entry.capability),
                            class = class.name,
                        ));
                        paragraphs.push(paragraph);
                    }
                }
            }
        }
    }
    for constraint in &actors.never_both {
        paragraphs.push(format!(
            "// never_both: {}",
            constraint.capabilities.join(", ")
        ));
    }
    // Delegations are evidence comments only: like `never_both`, the driver
    // enforces them at compile time and the authorization gateway enforces
    // them at runtime, so neither policies nor schema change. The count is
    // the number of permit entries — what the gateway would grant. A
    // declared purpose appends ` purpose: <P>`; without one the line ends
    // right after the count.
    for delegation in &actors.delegations {
        let permits = delegation
            .entries
            .iter()
            .filter(|entry| entry.effect == GrantEffect::Permit)
            .count();
        let mut line = format!(
            "// delegation {}: {} -> {} ({} capabilities)",
            delegation.name, delegation.from, delegation.to, permits
        );
        if let Some(purpose) = &delegation.purpose {
            line.push_str(&format!(" purpose: {purpose}"));
        }
        // Session-restricted entries (pherolang#469) are annotated on the
        // evidence line — ` sessions: <Capability>=<kind>, ...` in IR order —
        // so the gateway enforcing the delegation sees the restriction; a
        // delegation of only `any` entries keeps its exact line.
        let restricted: Vec<String> = delegation
            .entries
            .iter()
            .filter_map(|entry| {
                session_kind_literal(entry.session_kind)
                    .map(|kind| format!("{}={kind}", entry.capability))
            })
            .collect();
        if !restricted.is_empty() {
            line.push_str(&format!(" sessions: {}", restricted.join(", ")));
        }
        paragraphs.push(line);
    }
    let mut out = paragraphs.join("\n\n");
    out.push('\n');
    Ok(out)
}
