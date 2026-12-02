//! Event versioning and compatibility (pherolang#462).
//!
//! An event is a contract between a producer and consumers the producer
//! never sees. [`classify`] compares an old and a new [`EventDef`] (the
//! same event, two artifacts) and names every difference as **additive**
//! (an existing consumer keeps working) or **breaking**, each with a
//! test-citable rule id (`docs/EVENTS.md#versions-and-compatibility` owns
//! the table):
//!
//! | Rule | Additive | Breaking |
//! |---|---|---|
//! | EVC1 events | a new event | a removed event |
//! | EVC2 payload | a new field | a removed field; a changed field type |
//! | EVC3 publication | a new channel publishing the event | a channel no longer publishing it |
//! | EVC6 internal events | any change to an event that is internal (`publish X as Y`) on both sides — consumers see only its integration event | an event that turns internal (consumers lose it) |
//!
//! [`check_versions`] then applies the version rule: a **breaking change
//! under an unchanged major version is an error** (EVC4), and an absent or
//! malformed version on either side cannot vouch for anything (EVC5) —
//! the `.cmmn` CV6/CV7 discipline, over the same strict `X.Y.Z` reading
//! ([`phero_ir::version::strict_version`]).
//!
//! [`report`] composes both over two artifacts into the [`CompatReport`]
//! that `pherolang artifact check <new> --against <old>` prints for event
//! contracts.

use phero_ir::events::{EventDef, EventModel};
use phero_ir::version::{format_version, strict_version};

/// Whether a difference is safe for existing consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    /// Existing consumers keep working.
    Additive,
    /// Existing consumers may break.
    Breaking,
}

impl Impact {
    /// The lowercase label (`additive` / `breaking`).
    pub fn label(self) -> &'static str {
        match self {
            Impact::Additive => "additive",
            Impact::Breaking => "breaking",
        }
    }
}

/// One classified difference between two definitions of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The rule that classified it (`EVC2`, `EVC3`, `EVC6`).
    pub rule: &'static str,
    /// Its impact.
    pub impact: Impact,
    /// What changed, naming the element.
    pub detail: String,
}

/// The classification of one event across two artifacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    /// The event name.
    pub event: String,
    /// The old definition's version, as written.
    pub old_version: Option<String>,
    /// The new definition's version, as written.
    pub new_version: Option<String>,
    /// Every difference, in rule then declaration order.
    pub changes: Vec<Change>,
}

impl Classification {
    /// The overall impact: breaking when any change is.
    pub fn impact(&self) -> Option<Impact> {
        self.changes.iter().map(|change| change.impact).max()
    }
}

fn change(rule: &'static str, impact: Impact, detail: String) -> Change {
    Change {
        rule,
        impact,
        detail,
    }
}

/// The channels of `model` publishing `event`, in declaration order.
fn channels_of<'m>(model: &'m EventModel, event: &str) -> Vec<&'m str> {
    model
        .channels
        .iter()
        .filter(|channel| channel.publishes.iter().any(|p| p.event == event))
        .map(|channel| channel.name.as_str())
        .collect()
}

/// Classifies every difference between `old` and `new` — the same event
/// (`old_def`/`new_def`) in two artifacts, whose channels and mappings
/// the publication and internal-event rules read.
pub fn classify(
    old: &EventModel,
    old_def: &EventDef,
    new: &EventModel,
    new_def: &EventDef,
) -> Classification {
    let mut changes = Vec::new();
    let was_internal = old.published_as(&old_def.name);
    let is_internal = new.published_as(&new_def.name);

    // EVC2 — payload.
    for field in &old_def.fields {
        match new_def.fields.iter().find(|f| f.name == field.name) {
            None => changes.push(change(
                "EVC2",
                Impact::Breaking,
                format!("field '{}' removed", field.name),
            )),
            Some(current) if current.ty != field.ty => changes.push(change(
                "EVC2",
                Impact::Breaking,
                format!("field '{}' changed type", field.name),
            )),
            Some(_) => {}
        }
    }
    for field in &new_def.fields {
        if !old_def.fields.iter().any(|f| f.name == field.name) {
            changes.push(change(
                "EVC2",
                Impact::Additive,
                format!("field '{}' added", field.name),
            ));
        }
    }

    // EVC3 — publication.
    let old_channels = channels_of(old, &old_def.name);
    let new_channels = channels_of(new, &new_def.name);
    for channel in &old_channels {
        if !new_channels.contains(channel) {
            changes.push(change(
                "EVC3",
                Impact::Breaking,
                format!("no longer published on channel '{channel}'"),
            ));
        }
    }
    for channel in &new_channels {
        if !old_channels.contains(channel) {
            changes.push(change(
                "EVC3",
                Impact::Additive,
                format!("now published on channel '{channel}'"),
            ));
        }
    }

    // EVC6 — internal events. An event internal on both sides never
    // reaches a consumer: its changes are reclassified additive. Turning
    // internal withdraws the published shape.
    match (was_internal, is_internal) {
        (Some(_), Some(_)) => {
            for change in &mut changes {
                if change.impact == Impact::Breaking {
                    change.impact = Impact::Additive;
                    change.detail.push_str(" (internal event)");
                }
            }
        }
        (None, Some(to)) => changes.push(change(
            "EVC6",
            Impact::Breaking,
            format!("now internal, published as '{to}'"),
        )),
        (Some(to), None) => changes.push(change(
            "EVC6",
            Impact::Additive,
            format!("no longer internal (was published as '{to}')"),
        )),
        (None, None) => {}
    }

    Classification {
        event: new_def.name.clone(),
        old_version: old_def.version.clone(),
        new_version: new_def.version.clone(),
        changes,
    }
}

/// A violated version rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionViolation {
    /// The rule (`EVC4` or `EVC5`).
    pub rule: &'static str,
    /// The event name.
    pub event: String,
    /// What is wrong.
    pub message: String,
}

/// Applies the version rule to a classification: a breaking change needs a
/// new **major** version (EVC4); a breaking change between unversioned (or
/// malformed) definitions cannot be vouched for either (EVC5). Additive and
/// unchanged events never violate.
pub fn check_versions(classification: &Classification) -> Option<VersionViolation> {
    if classification.impact() != Some(Impact::Breaking) {
        return None;
    }
    let parsed = (
        classification
            .old_version
            .as_deref()
            .and_then(strict_version),
        classification
            .new_version
            .as_deref()
            .and_then(strict_version),
    );
    match parsed {
        (Some(old), Some(new)) if new.0 > old.0 => None,
        (Some(old), Some(new)) => Some(VersionViolation {
            rule: "EVC4",
            event: classification.event.clone(),
            message: format!(
                "a breaking change under an unchanged major version ({} -> {}); bump the major \
                 version",
                format_version(old),
                format_version(new)
            ),
        }),
        _ => Some(VersionViolation {
            rule: "EVC5",
            event: classification.event.clone(),
            message: "a breaking change between definitions that do not both declare a \
                      `version \"X.Y.Z\"`; version the event and bump the major version"
                .to_string(),
        }),
    }
}

/// One line of a [`CompatReport`]: an informational line (the CLI's
/// stdout) or an error (its stderr, prefixed with `error: <file>: `).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportLine {
    /// A classification line: an event header or an indented change.
    Info(String),
    /// A refusal: a version-rule violation or a removed event.
    Error(String),
}

/// The compatibility report of an event contract against a previous one:
/// the text behind `pherolang artifact check <new> --against <old>` for
/// `.evt` artifacts, built without printing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatReport {
    /// Every line, in report order.
    pub lines: Vec<ReportLine>,
    /// `false` when a version rule (EVC4/EVC5) fails or a published event
    /// was removed.
    pub compatible: bool,
}

impl std::fmt::Display for CompatReport {
    /// Every line in order, one per line, errors prefixed with `error: `.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for line in &self.lines {
            match line {
                ReportLine::Info(text) => writeln!(formatter, "{text}")?,
                ReportLine::Error(text) => writeln!(formatter, "error: {text}")?,
            }
        }
        Ok(())
    }
}

/// Classifies every event of `new` against the same-named event of `old`:
/// one header line per event and one indented line per difference; an
/// event new in `new` is additive (EVC1), an event gone from it breaking —
/// unless it was internal, which no consumer ever saw. The report is
/// incompatible when a version rule (EVC4/EVC5) fails or a published event
/// was removed.
pub fn report(old: &EventModel, new: &EventModel) -> CompatReport {
    let mut lines = Vec::new();
    let mut compatible = true;
    let version = |version: &Option<String>| version.clone().unwrap_or_else(|| "-".to_string());
    for event in &new.events {
        let Some(previous) = old.events.iter().find(|e| e.name == event.name) else {
            lines.push(ReportLine::Info(format!(
                "event {} (new, {}): additive",
                event.name,
                version(&event.version)
            )));
            continue;
        };
        let classification = classify(old, previous, new, event);
        let verdict = match classification.impact() {
            None => "unchanged",
            Some(impact) => impact.label(),
        };
        lines.push(ReportLine::Info(format!(
            "event {} {} -> {}: {verdict}",
            event.name,
            version(&previous.version),
            version(&event.version)
        )));
        for change in &classification.changes {
            lines.push(ReportLine::Info(format!(
                "  {} {}: {}",
                change.rule,
                change.impact.label(),
                change.detail
            )));
        }
        if let Some(violation) = check_versions(&classification) {
            lines.push(ReportLine::Error(format!(
                "event '{}': {} ({})",
                violation.event, violation.message, violation.rule
            )));
            compatible = false;
        }
    }
    for event in &old.events {
        if new.events.iter().any(|e| e.name == event.name) {
            continue;
        }
        if old.published_as(&event.name).is_some() {
            lines.push(ReportLine::Info(format!(
                "event {} {} -> (removed): additive (internal event)",
                event.name,
                version(&event.version)
            )));
            continue;
        }
        lines.push(ReportLine::Info(format!(
            "event {} {} -> (removed): breaking",
            event.name,
            version(&event.version)
        )));
        lines.push(ReportLine::Error(format!(
            "event '{}' was removed; its consumers have no contract (EVC1)",
            event.name
        )));
        compatible = false;
    }
    CompatReport { lines, compatible }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phero_ir::events::{ChannelDef, EventField, EventMapping};
    use phero_ir::{PrimitiveType, TypeRef};

    fn event(name: &str, version: &str, fields: &[(&str, PrimitiveType)]) -> EventDef {
        let mut event = EventDef::new(name);
        event.version = Some(version.to_string());
        for (field, ty) in fields {
            event
                .fields
                .push(EventField::new(*field, TypeRef::Primitive(*ty)));
        }
        event
    }

    fn model(events: Vec<EventDef>) -> EventModel {
        let mut model = EventModel::new();
        model.events = events;
        model
    }

    #[test]
    fn a_new_field_is_additive_and_needs_no_bump() {
        let old = model(vec![event(
            "Placed",
            "1.0.0",
            &[("id", PrimitiveType::String)],
        )]);
        let new = model(vec![event(
            "Placed",
            "1.0.0",
            &[("id", PrimitiveType::String), ("total", PrimitiveType::Int)],
        )]);
        let report = report(&old, &new);
        assert!(report.compatible, "{report}");
        assert_eq!(
            report.to_string(),
            "event Placed 1.0.0 -> 1.0.0: additive\n  EVC2 additive: field 'total' added\n"
        );
    }

    #[test]
    fn a_removed_field_needs_a_major_bump() {
        let old = model(vec![event(
            "Placed",
            "1.0.0",
            &[("id", PrimitiveType::String), ("total", PrimitiveType::Int)],
        )]);
        let minor = model(vec![event(
            "Placed",
            "1.1.0",
            &[("id", PrimitiveType::String)],
        )]);
        let report_minor = report(&old, &minor);
        assert!(!report_minor.compatible);
        assert!(
            report_minor.to_string().contains("(EVC4)"),
            "{report_minor}"
        );
        let major = model(vec![event(
            "Placed",
            "2.0.0",
            &[("id", PrimitiveType::String)],
        )]);
        assert!(report(&old, &major).compatible);
    }

    #[test]
    fn a_changed_type_without_versions_is_evc5() {
        let mut old_event = event("Placed", "1.0.0", &[("id", PrimitiveType::String)]);
        old_event.version = None;
        let mut new_event = event("Placed", "1.0.0", &[("id", PrimitiveType::Int)]);
        new_event.version = None;
        let report = report(&model(vec![old_event]), &model(vec![new_event]));
        assert!(!report.compatible);
        assert!(report.to_string().contains("(EVC5)"), "{report}");
    }

    #[test]
    fn a_removed_published_event_is_breaking_and_an_internal_one_is_not() {
        let old = model(vec![
            event("Placed", "1.0.0", &[("id", PrimitiveType::String)]),
            event("PlacedV1", "1.0.0", &[("id", PrimitiveType::String)]),
        ])
        .channel(ChannelDef::new("orders").publishes("PlacedV1"));
        let mut old_mapped = old.clone();
        old_mapped.mappings.push(EventMapping {
            from: "Placed".to_string(),
            to: "PlacedV1".to_string(),
            bindings: Vec::new(),
        });
        let new = model(vec![event(
            "PlacedV1",
            "1.0.0",
            &[("id", PrimitiveType::String)],
        )])
        .channel(ChannelDef::new("orders").publishes("PlacedV1"));
        assert!(!report(&old, &new).compatible);
        let report = report(&old_mapped, &new);
        assert!(report.compatible, "{report}");
    }

    #[test]
    fn an_internal_events_changes_are_additive_and_turning_internal_breaks() {
        let mapping = EventMapping {
            from: "Placed".to_string(),
            to: "PlacedV1".to_string(),
            bindings: Vec::new(),
        };
        let mut old = model(vec![
            event("Placed", "1.0.0", &[("id", PrimitiveType::String)]),
            event("PlacedV1", "1.0.0", &[("id", PrimitiveType::String)]),
        ]);
        old.mappings.push(mapping.clone());
        let mut new = model(vec![
            event("Placed", "1.0.0", &[("orderId", PrimitiveType::String)]),
            event("PlacedV1", "1.0.0", &[("id", PrimitiveType::String)]),
        ]);
        new.mappings.push(mapping);
        assert!(report(&old, &new).compatible);

        let unmapped = model(vec![
            event("Placed", "1.0.0", &[("id", PrimitiveType::String)]),
            event("PlacedV1", "1.0.0", &[("id", PrimitiveType::String)]),
        ]);
        let report = report(&unmapped, &old);
        assert!(!report.compatible);
        assert!(report.to_string().contains("EVC6 breaking"), "{report}");
    }

    #[test]
    fn a_dropped_channel_publication_is_breaking() {
        let old = model(vec![event("Placed", "1.0.0", &[])])
            .channel(ChannelDef::new("orders").publishes("Placed"));
        let new = model(vec![event("Placed", "1.0.1", &[])]).channel(ChannelDef::new("orders"));
        let report = report(&old, &new);
        assert!(!report.compatible);
        assert!(
            report
                .to_string()
                .contains("EVC3 breaking: no longer published on channel 'orders'"),
            "{report}"
        );
    }
}
