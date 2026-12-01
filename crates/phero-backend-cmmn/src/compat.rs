//! Case versioning and compatibility (CM7, issue pherolang#431).
//!
//! Cases are long-running: an instance started under one definition may
//! still be open when the definition changes. [`classify`] compares an old
//! and a new [`CaseDef`] and names every difference as **additive** (safe
//! for running instances) or **breaking**, each with a test-citable rule id
//! (`docs/CMMN.md#versioning` owns the table):
//!
//! | Rule | Additive | Breaking |
//! |---|---|---|
//! | CV1 plan items | a new item that is not `required` (discretionary, optional, a milestone, or a timer) | a new `required` item; a removed or renamed item; a changed kind; an item turned `required`; a changed timer duration or repetition |
//! | CV2 criteria | a new alternative criterion, or a criterion whose `when` is dropped (relaxed) | a removed criterion, an added or changed `when` (tightened), any exit-criterion change |
//! | CV3 case file | a new optional item (lower bound 0) | a new required item; a removed item; a changed type or multiplicity |
//! | CV4 roles | a new role | a removed role; a changed actor binding; a changed performer |
//! | CV5 bindings | — | a changed `execute` or `invokes` binding; a changed parameter or input/output mapping |
//! | CV8 start trigger | a new start trigger | a changed or removed start trigger |
//!
//! [`check_versions`] then applies the version rule: a **breaking change
//! under an unchanged major version is an error** (CV6), and an absent or
//! malformed version on either side cannot vouch for anything (CV7).
//!
//! [`report`] composes both over two artifacts' cases into the
//! [`CompatReport`] that `pherolang artifact check <new> --against <old>`
//! prints (pherolang#471), so a host classifies case versions without
//! copying the CLI's glue.

use std::collections::BTreeSet;

use phero_ir::cmmn::{CaseDef, Criterion, PlanItem, PlanItemKind};

/// Whether a difference is safe for running instances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    /// Running instances keep their meaning under the new definition.
    Additive,
    /// Running instances may be invalidated by the new definition.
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

/// One classified difference between two case definitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The rule that classified it (`CV1`–`CV5`, `CV8`).
    pub rule: &'static str,
    /// Its impact.
    pub impact: Impact,
    /// What changed, naming the element.
    pub detail: String,
}

/// The classification of one case across two definitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    /// The case name.
    pub case: String,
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

fn is_required(item: &PlanItem) -> bool {
    item.control
        .as_ref()
        .is_some_and(|control| control.required)
}

fn kind_label(kind: &PlanItemKind) -> &'static str {
    match kind {
        PlanItemKind::Task(_) => "task",
        PlanItemKind::Service(_) => "service",
        PlanItemKind::Milestone => "milestone",
        PlanItemKind::Timer(_) => "timer",
        PlanItemKind::Stage(_) => "stage",
    }
}

/// Classifies every difference between `old` and `new` (the same case, two
/// definitions).
pub fn classify(old: &CaseDef, new: &CaseDef) -> Classification {
    let mut changes = Vec::new();
    plan_items(old, new, &mut changes);
    criteria(old, new, &mut changes);
    case_file(old, new, &mut changes);
    roles(old, new, &mut changes);
    bindings(old, new, &mut changes);
    start(old, new, &mut changes);
    Classification {
        case: new.name.clone(),
        old_version: old.version.clone(),
        new_version: new.version.clone(),
        changes,
    }
}

/// CV1 — plan items.
fn plan_items(old: &CaseDef, new: &CaseDef, changes: &mut Vec<Change>) {
    for item in &old.plan_items {
        match new
            .plan_items
            .iter()
            .find(|candidate| candidate.name == item.name)
        {
            None => changes.push(change(
                "CV1",
                Impact::Breaking,
                format!("plan item '{}' was removed or renamed", item.name),
            )),
            Some(next) => {
                if kind_label(&item.kind) != kind_label(&next.kind) {
                    changes.push(change(
                        "CV1",
                        Impact::Breaking,
                        format!(
                            "plan item '{}' changed kind from {} to {}",
                            item.name,
                            kind_label(&item.kind),
                            kind_label(&next.kind)
                        ),
                    ));
                }
                if let (PlanItemKind::Timer(before), PlanItemKind::Timer(after)) =
                    (&item.kind, &next.kind)
                {
                    if before != after {
                        changes.push(change(
                            "CV1",
                            Impact::Breaking,
                            format!("timer '{}' changed its duration or repetition", item.name),
                        ));
                    }
                }
                if !is_required(item) && is_required(next) {
                    changes.push(change(
                        "CV1",
                        Impact::Breaking,
                        format!("plan item '{}' became required", item.name),
                    ));
                } else if is_required(item) && !is_required(next) {
                    changes.push(change(
                        "CV1",
                        Impact::Additive,
                        format!("plan item '{}' is no longer required", item.name),
                    ));
                }
            }
        }
    }
    for item in &new.plan_items {
        if old
            .plan_items
            .iter()
            .any(|candidate| candidate.name == item.name)
        {
            continue;
        }
        let (impact, what) = if is_required(item) {
            (Impact::Breaking, "required ")
        } else {
            (Impact::Additive, "")
        };
        changes.push(change(
            "CV1",
            impact,
            format!("new {what}{} '{}'", kind_label(&item.kind), item.name),
        ));
    }
}

/// A criterion's identity for comparison: its on-parts.
fn on_parts_key(criterion: &Criterion) -> String {
    serde_json::to_string(&criterion.on_parts).unwrap_or_default()
}

/// CV2 — entry criteria are alternatives (any one opens the item): a new
/// alternative or a dropped `when` relaxes; a removed alternative or an
/// added/changed `when` tightens. Exit criteria end running work, so any
/// change to them is breaking.
fn criteria(old: &CaseDef, new: &CaseDef, changes: &mut Vec<Change>) {
    for item in &old.plan_items {
        let Some(next) = new
            .plan_items
            .iter()
            .find(|candidate| candidate.name == item.name)
        else {
            continue;
        };
        for criterion in &item.entry {
            let key = on_parts_key(criterion);
            match next
                .entry
                .iter()
                .find(|candidate| on_parts_key(candidate) == key)
            {
                None => changes.push(change(
                    "CV2",
                    Impact::Breaking,
                    format!(
                        "an entry criterion of '{}' was removed (tightened)",
                        item.name
                    ),
                )),
                Some(candidate) if candidate.when == criterion.when => {}
                Some(candidate) if candidate.when.is_none() => changes.push(change(
                    "CV2",
                    Impact::Additive,
                    format!(
                        "an entry criterion of '{}' dropped its `when` (relaxed)",
                        item.name
                    ),
                )),
                Some(_) => changes.push(change(
                    "CV2",
                    Impact::Breaking,
                    format!(
                        "an entry criterion of '{}' gained or changed its `when` (tightened)",
                        item.name
                    ),
                )),
            }
        }
        for criterion in &next.entry {
            let key = on_parts_key(criterion);
            if !item
                .entry
                .iter()
                .any(|candidate| on_parts_key(candidate) == key)
            {
                changes.push(change(
                    "CV2",
                    Impact::Additive,
                    format!(
                        "'{}' gained an alternative entry criterion (relaxed)",
                        item.name
                    ),
                ));
            }
        }
        if item.exit != next.exit {
            changes.push(change(
                "CV2",
                Impact::Breaking,
                format!("the exit criteria of '{}' changed", item.name),
            ));
        }
    }
}

/// CV3 — the case file.
fn case_file(old: &CaseDef, new: &CaseDef, changes: &mut Vec<Change>) {
    for item in &old.case_file {
        match new
            .case_file
            .iter()
            .find(|candidate| candidate.name == item.name)
        {
            None => changes.push(change(
                "CV3",
                Impact::Breaking,
                format!("case-file item '{}' was removed or renamed", item.name),
            )),
            Some(next) => {
                if next.ty != item.ty {
                    changes.push(change(
                        "CV3",
                        Impact::Breaking,
                        format!("case-file item '{}' changed type", item.name),
                    ));
                }
                if next.multiplicity != item.multiplicity {
                    changes.push(change(
                        "CV3",
                        Impact::Breaking,
                        format!("case-file item '{}' changed multiplicity", item.name),
                    ));
                }
            }
        }
    }
    for item in &new.case_file {
        if old
            .case_file
            .iter()
            .any(|candidate| candidate.name == item.name)
        {
            continue;
        }
        let impact = if item.multiplicity.lower == 0 {
            Impact::Additive
        } else {
            Impact::Breaking
        };
        changes.push(change(
            "CV3",
            impact,
            format!(
                "new {}case-file item '{}'",
                if impact == Impact::Breaking {
                    "required "
                } else {
                    "optional "
                },
                item.name
            ),
        ));
    }
}

/// CV4 — roles and performers.
fn roles(old: &CaseDef, new: &CaseDef, changes: &mut Vec<Change>) {
    for role in &old.roles {
        match new
            .roles
            .iter()
            .find(|candidate| candidate.name == role.name)
        {
            None => changes.push(change(
                "CV4",
                Impact::Breaking,
                format!("role '{}' was removed or renamed", role.name),
            )),
            Some(next) if next.actor != role.actor => changes.push(change(
                "CV4",
                Impact::Breaking,
                format!("role '{}' changed its actor binding", role.name),
            )),
            Some(_) => {}
        }
    }
    let old_roles: BTreeSet<&str> = old.roles.iter().map(|role| role.name.as_str()).collect();
    for role in &new.roles {
        if !old_roles.contains(role.name.as_str()) {
            changes.push(change(
                "CV4",
                Impact::Additive,
                format!("new role '{}'", role.name),
            ));
        }
    }
    for item in &old.plan_items {
        let Some(next) = new
            .plan_items
            .iter()
            .find(|candidate| candidate.name == item.name)
        else {
            continue;
        };
        if let (PlanItemKind::Task(before), PlanItemKind::Task(after)) = (&item.kind, &next.kind) {
            if before.performer != after.performer {
                changes.push(change(
                    "CV4",
                    Impact::Breaking,
                    format!("task '{}' changed its performer", item.name),
                ));
            }
        }
    }
}

/// CV5 — the `execute` and `invokes` bindings (the authored spellings; a
/// consumer wires running work by them) and their parameter mappings
/// (pherolang#467): running work hands its executor what they map.
fn bindings(old: &CaseDef, new: &CaseDef, changes: &mut Vec<Change>) {
    for item in &old.plan_items {
        let Some(next) = new
            .plan_items
            .iter()
            .find(|candidate| candidate.name == item.name)
        else {
            continue;
        };
        if let (PlanItemKind::Service(before), PlanItemKind::Service(after)) =
            (&item.kind, &next.kind)
        {
            if before.execute != after.execute {
                changes.push(change(
                    "CV5",
                    Impact::Breaking,
                    format!(
                        "service '{}' changed its execute binding from '{}' to '{}'",
                        item.name, before.execute, after.execute
                    ),
                ));
            } else if before.parameters != after.parameters {
                changes.push(change(
                    "CV5",
                    Impact::Breaking,
                    format!("service '{}' changed its parameter bindings", item.name),
                ));
            }
        }
        let before = item
            .decision_task
            .as_ref()
            .map(|binding| (&binding.invokes, &binding.pin));
        let after = next
            .decision_task
            .as_ref()
            .map(|binding| (&binding.invokes, &binding.pin));
        if before != after {
            changes.push(change(
                "CV5",
                Impact::Breaking,
                format!("decision task '{}' changed its invokes binding", item.name),
            ));
        } else {
            let mappings = |binding: &phero_ir::cmmn::DecisionTaskBinding| {
                (
                    binding.inputs.clone(),
                    binding.outputs.clone(),
                    binding.input_sources.clone(),
                    binding.output_targets.clone(),
                )
            };
            if item.decision_task.as_ref().map(mappings)
                != next.decision_task.as_ref().map(mappings)
            {
                changes.push(change(
                    "CV5",
                    Impact::Breaking,
                    format!(
                        "decision task '{}' changed its input/output mappings",
                        item.name
                    ),
                ));
            }
        }
    }
}

/// CV8 — the start trigger (pherolang#463): a host starts instances on it,
/// so adding one is additive (nothing started before relied on it) while
/// changing or removing one changes when instances start.
fn start(old: &CaseDef, new: &CaseDef, changes: &mut Vec<Change>) {
    match (&old.start, &new.start) {
        (None, Some(start)) => changes.push(change(
            "CV8",
            Impact::Additive,
            format!("new start trigger on '{}'", start.item),
        )),
        (Some(start), None) => changes.push(change(
            "CV8",
            Impact::Breaking,
            format!("the start trigger on '{}' was removed", start.item),
        )),
        (Some(before), Some(after)) if before != after => changes.push(change(
            "CV8",
            Impact::Breaking,
            format!("the start trigger changed from '{}'", before.item),
        )),
        _ => {}
    }
}

/// A version-rule violation (CV6/CV7) for one classified case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionViolation {
    /// The rule (`CV6` or `CV7`).
    pub rule: &'static str,
    /// The case name.
    pub case: String,
    /// What is wrong.
    pub message: String,
}

/// The strict `MAJOR.MINOR.PATCH` of a version string.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((major, minor, patch))
}

/// Applies the version rule to a classification: a breaking change needs a
/// new **major** version (CV6); a breaking change between unversioned (or
/// malformed) definitions cannot be vouched for either (CV7). Additive and
/// unchanged cases never violate.
pub fn check_versions(classification: &Classification) -> Option<VersionViolation> {
    if classification.impact() != Some(Impact::Breaking) {
        return None;
    }
    let parsed = (
        classification
            .old_version
            .as_deref()
            .and_then(parse_version),
        classification
            .new_version
            .as_deref()
            .and_then(parse_version),
    );
    match parsed {
        (Some(old), Some(new)) if new.0 > old.0 => None,
        (Some(old), Some(new)) => Some(VersionViolation {
            rule: "CV6",
            case: classification.case.clone(),
            message: format!(
                "a breaking change under an unchanged major version ({} -> {}); bump the major \
                 version",
                format_version(old),
                format_version(new)
            ),
        }),
        _ => Some(VersionViolation {
            rule: "CV7",
            case: classification.case.clone(),
            message: "a breaking change between definitions that do not both declare a \
                      `version \"X.Y.Z\"`; version the case and bump the major version"
                .to_string(),
        }),
    }
}

fn format_version((major, minor, patch): (u64, u64, u64)) -> String {
    format!("{major}.{minor}.{patch}")
}

/// One line of a [`CompatReport`]: an informational line (what the CLI
/// prints on stdout) or an error (what it prints on stderr, prefixed with
/// `error: <file>: `).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportLine {
    /// A classification line: a case header or an indented change.
    Info(String),
    /// A refusal: a version-rule violation or a removed case.
    Error(String),
}

/// The compatibility report of an artifact's cases against a previous
/// artifact's cases (issue pherolang#471): the text behind
/// `pherolang artifact check <new> --against <old>`, built without printing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatReport {
    /// Every line, in report order.
    pub lines: Vec<ReportLine>,
    /// `false` when a version rule (CV6/CV7) fails or a case was removed.
    pub compatible: bool,
}

impl CompatReport {
    /// The informational lines (the CLI's stdout).
    pub fn info(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().filter_map(|line| match line {
            ReportLine::Info(text) => Some(text.as_str()),
            ReportLine::Error(_) => None,
        })
    }

    /// The error lines, unprefixed (the CLI's stderr, after `error: <file>: `).
    pub fn errors(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().filter_map(|line| match line {
            ReportLine::Error(text) => Some(text.as_str()),
            ReportLine::Info(_) => None,
        })
    }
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

/// Classifies every case of `new` against the same-named case of `old`
/// (CM7): one header line per case and one indented line per difference; a
/// case new in `new` is additive, a case gone from it breaking. The report
/// is incompatible when a version rule (CV6/CV7) fails or a case was
/// removed.
pub fn report(old: &[CaseDef], new: &[CaseDef]) -> CompatReport {
    let mut lines = Vec::new();
    let mut compatible = true;
    let version = |version: &Option<String>| version.clone().unwrap_or_else(|| "-".to_string());
    for case in new {
        let Some(previous) = old.iter().find(|candidate| candidate.name == case.name) else {
            lines.push(ReportLine::Info(format!(
                "case {} (new, {}): additive",
                case.name,
                version(&case.version)
            )));
            continue;
        };
        let classification = classify(previous, case);
        let verdict = match classification.impact() {
            None => "unchanged",
            Some(impact) => impact.label(),
        };
        lines.push(ReportLine::Info(format!(
            "case {} {} -> {}: {verdict}",
            case.name,
            version(&previous.version),
            version(&case.version)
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
                "case '{}': {} ({})",
                violation.case, violation.message, violation.rule
            )));
            compatible = false;
        }
    }
    for case in old {
        if !new.iter().any(|candidate| candidate.name == case.name) {
            lines.push(ReportLine::Info(format!(
                "case {} {} -> (removed): breaking",
                case.name,
                version(&case.version)
            )));
            lines.push(ReportLine::Error(format!(
                "case '{}' was removed; running instances have no definition (CV1)",
                case.name
            )));
            compatible = false;
        }
    }
    CompatReport { lines, compatible }
}
