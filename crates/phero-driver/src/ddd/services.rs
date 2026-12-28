//! Service lowering and the delegation, inject, decision-link, and
//! emission-link deferred rules (8, 9, 17, 23).

use std::collections::BTreeSet;

use phero_diagnostics::ddd::{
    E_NARROWED_DELEGATION_THROWS, E_TRANSITION_NOT_SAVE, E_TRANSITION_QUALIFIER_REQUIRED,
    E_UNKNOWN_TRANSITION_TRIGGER,
};
use phero_diagnostics::design::{
    E_DUPLICATE_DESIGN_NAME, E_UNKNOWN_DELEGATION_TARGET, E_UNKNOWN_DEPENDENCY,
};
use phero_diagnostics::dmn::{
    E_AMBIGUOUS_SERVICE_VERSION, E_NO_USABLE_SERVICE_VERSION, E_PINNED_VERSION_NOT_AVAILABLE,
    E_UNKNOWN_INJECTED_SERVICE, E_UNKNOWN_INVOKED_SERVICE, E_UNKNOWN_OPERATION_EMITTED_EVENT,
};
use phero_ir::ddd::{
    DddParam, DddTypeRef, DecisionPin, Delegation, EmissionContract, ErrorRef, Service,
    ServiceOperation, TransitionRef,
};
use phero_ir::dmn::VersionPin;
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;
use crate::lower::DomainPackage;

use super::emissions::{lower_emissions, EmissionScope};
use super::errors::ErrorTable;
use super::invocations::{lower_invocations, InvocationScope};
use super::*;

/// The names an injection or delegation can target: the application's
/// services, repositories, and searches.
fn injectable<'a>(
    services: &'a [(String, ServiceEntry)],
    repositories: &'a [(String, RepositoryEntry)],
    searches: &'a [(String, SearchEntry)],
) -> impl Iterator<Item = &'a String> {
    let services = services.iter().map(|(name, _)| name);
    let repositories = repositories.iter().map(|(name, _)| name);
    services
        .chain(repositories)
        .chain(searches.iter().map(|(name, _)| name))
}

/// Rule 9 — every injected dependency names a service, repository, or
/// search of the application.
pub(crate) fn rule_9_resolve_injects(
    inject_checks: &[InjectCheck<'_>],
    services: &[(String, ServiceEntry)],
    repositories: &[(String, RepositoryEntry)],
    searches: &[(String, SearchEntry)],
) -> Vec<Diagnostic> {
    let mut local: Vec<Diagnostic> = Vec::new();
    for check in inject_checks {
        let known = services
            .iter()
            .any(|(name, _)| *name == check.dependency.text)
            || repositories
                .iter()
                .any(|(name, _)| *name == check.dependency.text)
            || searches
                .iter()
                .any(|(name, _)| *name == check.dependency.text);
        if !known {
            local.push(
                Diagnostic::error(
                    format!("unknown dependency '{}'", check.dependency.text),
                    Some(check.dependency.span),
                )
                .numbered(E_UNKNOWN_DEPENDENCY)
                .with_help(format!(
                    "'{}' is not a service, repository, or search declared in this \
                     application",
                    check.dependency.text
                ))
                .with_suggestion(
                    &check.dependency.text,
                    injectable(services, repositories, searches),
                ),
            );
        }
    }
    local
}
/// Rule 8 — delegations resolve to a service, repository, or search of the
/// application, and name an operation on it; a service delegating to a
/// repository or search of another module breaks the module coupling rule.
pub(crate) fn rule_8_resolve_delegations(
    delegation_checks: &[DelegationCheck<'_>],
    services: &[(String, ServiceEntry)],
    repositories: &[(String, RepositoryEntry)],
    searches: &[(String, SearchEntry)],
    error_table: &ErrorTable,
) -> Vec<Diagnostic> {
    let mut local: Vec<Diagnostic> = Vec::new();
    for check in delegation_checks {
        let target = check.delegation.target.full_name();
        let operation = check.delegation.operation.text.as_str();
        if let Some((_, entry)) = services.iter().find(|(name, _)| *name == target) {
            if !entry.ops.iter().any(|op| op == operation) {
                local.push(
                    Diagnostic::error(
                        format!("service '{target}' has no operation '{operation}'"),
                        Some(check.delegation.span),
                    )
                    .numbered(E_UNKNOWN_DELEGATION_TARGET)
                    .with_suggestion(operation, &entry.ops),
                );
            } else {
                check_delegation_superset(
                    check,
                    &entry.module,
                    &entry.op_throws,
                    &target,
                    operation,
                    error_table,
                    &mut local,
                );
            }
        } else if let Some((_, entry)) = repositories.iter().find(|(name, _)| *name == target) {
            if entry.module != check.module {
                local.push(module_coupling_diagnostic(
                    "Repository",
                    &target,
                    check.delegation.span,
                    &check.module,
                    &entry.module,
                ));
            }
            if !entry.ops.iter().any(|op| op == operation) {
                local.push(
                    Diagnostic::error(
                        format!("repository '{target}' has no operation '{operation}'"),
                        Some(check.delegation.span),
                    )
                    .numbered(E_UNKNOWN_DELEGATION_TARGET)
                    .with_suggestion(operation, &entry.ops),
                );
            } else {
                check_delegation_superset(
                    check,
                    &entry.module,
                    &entry.op_throws,
                    &target,
                    operation,
                    error_table,
                    &mut local,
                );
            }
        } else if let Some((_, entry)) = searches.iter().find(|(name, _)| *name == target) {
            // A search projection exposes exactly one virtual operation,
            // `search`; coupling follows the repository rule.
            if entry.module != check.module {
                local.push(module_coupling_diagnostic(
                    "Search",
                    &target,
                    check.delegation.span,
                    &check.module,
                    &entry.module,
                ));
            }
            if operation != "search" {
                local.push(
                    Diagnostic::error(
                        format!("search '{target}' exposes only the virtual operation 'search'"),
                        Some(check.delegation.span),
                    )
                    .numbered(E_UNKNOWN_DELEGATION_TARGET),
                );
            }
        } else {
            local.push(
                Diagnostic::error(
                    format!("unknown delegation target '{target}'"),
                    Some(check.delegation.span),
                )
                .numbered(E_UNKNOWN_DELEGATION_TARGET)
                .with_help(
                    "delegate to an injected dependency: a service, repository, or \
                     search declared in this application",
                )
                .with_suggestion(&target, injectable(services, repositories, searches)),
            );
        }
    }
    local
}
/// Rule 8's contract-preserving half (DD7): a delegation's `throws` must be
/// a superset of the delegated operation's. A missing entry is `E0377`,
/// naming the error; when the target's error is module-private, the help
/// line names the application-scope fix (the delegating module cannot name
/// it any other way).
fn check_delegation_superset(
    check: &DelegationCheck<'_>,
    target_module: &str,
    target_throws: &[(String, Vec<String>)],
    target_name: &str,
    operation: &str,
    error_table: &ErrorTable,
    local: &mut Vec<Diagnostic>,
) {
    let Some((_, target_throws)) = target_throws.iter().find(|(name, _)| name == operation) else {
        return;
    };
    for missing in target_throws
        .iter()
        .filter(|name| !check.throws.iter().any(|declared| declared == *name))
    {
        let mut diagnostic = Diagnostic::error(
            format!(
                "{E_NARROWED_DELEGATION_THROWS} delegation on {} narrows the throws of \
                 '{target_name}.{operation}': missing '{missing}'",
                check.context
            ),
            Some(check.delegation.span),
        );
        diagnostic = if error_table.is_private_to(missing, target_module) {
            diagnostic.with_help(format!(
                "error '{missing}' is private to module '{target_module}'; declare it at \
                 application scope to use it across modules, then add it to this \
                 delegation's `throws`"
            ))
        } else {
            diagnostic.with_help(format!(
                "add `{missing}` to this delegation's `throws` clause — a delegation is \
                 contract-preserving, never narrower than its target"
            ))
        };
        local.push(diagnostic);
    }
}

/// Rule 17 — decision links: every decision-service reference (an
/// operation's `invokes` name, a service's `inject decision` name) must
/// exist in the union of the provided `.dmn` models' decision services.
/// Only the `_with_decisions` entry point validates; plain compiles record
/// the names unvalidated. The reference resolves by its **last segment**
/// (the same spelling the artifact lowers — the decision dimension's
/// services are flat names), and the names pool across every provided
/// model (a host passes all of the application's `.dmn` artifacts — the
/// rule-10 shape). An unknown reference errors with the
/// `phero_diagnostics::dmn` code prefixed onto the message (the
/// `driver.integrity` band precedent) and a did-you-mean help line naming
/// the declared set.
///
/// A reference may carry a **version pin** (pherolang#154): `version
/// compatible` or `version "X.Y.Z"`. Pinned references resolve through
/// the shared [`resolve_decision_service`] core — the same core the
/// `.cmmn` decision-task check runs — and the pin's failure modes error
/// `E0252`/`E0253`/`E0254` (the `phero_diagnostics::dmn` codes) with the
/// rule-17 shape: spanned on the reference, the verb and context phrasing
/// of the unknown-service errors.
pub(crate) fn rule_17_validate_decision_links(
    decision_checks: &[DecisionCheck<'_>],
    decisions: &[(String, phero_ir::dmn::DmnModel)],
) -> Vec<Diagnostic> {
    let mut local: Vec<Diagnostic> = Vec::new();
    // An empty bucket means no decision artifacts were provided at all —
    // the plain compiles' behavior exactly. A *non-empty* slice whose
    // models declare nothing still validates (everything is unknown).
    if decisions.is_empty() {
        return local;
    }
    let declared: BTreeSet<String> = decisions
        .iter()
        .flat_map(|(_, model)| model.services.iter().map(|service| service.name.clone()))
        .collect();
    for check in decision_checks {
        // The qualified name resolves by its last segment: a bare
        // `RiskScore` and a package-qualified `decisions.RiskScore` are
        // the same decision service.
        let name = check
            .name
            .segments
            .last()
            .map(|segment| segment.text.as_str())
            .unwrap_or_default();
        match resolve_decision_service(name, check.pin, decisions) {
            DecisionResolution::Resolved { .. } => {}
            DecisionResolution::Unknown => {
                let help = if declared.is_empty() {
                    "the decision models declare no decision services".to_string()
                } else {
                    format!(
                        "the decision models declare: {}",
                        declared.iter().cloned().collect::<Vec<_>>().join(", ")
                    )
                };
                let (code, verb) = match check.site {
                    DecisionSite::Invoked => (E_UNKNOWN_INVOKED_SERVICE, "invoked by"),
                    DecisionSite::Injected => (E_UNKNOWN_INJECTED_SERVICE, "injected by"),
                };
                local.push(
                    Diagnostic::error(
                        format!(
                            "{code} unknown decision service '{name}' {verb} {}",
                            check.context
                        ),
                        Some(check.name.span),
                    )
                    .with_help(help)
                    .with_suggestion(name, &declared),
                );
            }
            DecisionResolution::VersionMiss { pin, available } => {
                let help = available_versions_help(&available);
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_PINNED_VERSION_NOT_AVAILABLE} decision service '{name}' is \
                             not provided at version \"{pin}\" {} {}",
                            verb(&check.site),
                            check.context
                        ),
                        Some(check.name.span),
                    )
                    .with_help(help),
                );
            }
            DecisionResolution::Ambiguous { version, paths } => {
                let providers = paths
                    .iter()
                    .map(|path| format!("'{path}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_AMBIGUOUS_SERVICE_VERSION} decision service '{name}' at \
                             version \"{version}\" is ambiguous {} {}: provided by \
                             {providers}",
                            verb(&check.site),
                            check.context
                        ),
                        Some(check.name.span),
                    )
                    .with_help(
                        "keep one model per version in the provided bucket, or pin a \
                         version only one of them declares",
                    ),
                );
            }
            DecisionResolution::NoUsableVersion => {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_NO_USABLE_SERVICE_VERSION} decision service '{name}' \
                             declares no usable version {} {}",
                            verb(&check.site),
                            check.context
                        ),
                        Some(check.name.span),
                    )
                    .with_help(
                        "a `compatible` pin needs a model whose `version` metadata is \
                         strict \"X.Y.Z\"; the models providing it declare none",
                    ),
                );
            }
        }
    }
    local
}

/// The rule-17 verb phrase a decision-link site embeds in its messages:
/// `invoked by` (an operation's `invokes` entry) or `injected by` (a
/// service's `inject decision` line).
fn verb(site: &DecisionSite) -> &'static str {
    match site {
        DecisionSite::Invoked => "invoked by",
        DecisionSite::Injected => "injected by",
    }
}

/// Rule 23 — emitted-event links must exist in the provided `.evt`
/// contracts. Validated only when the bundle provides event models
/// ([`crate::CompileInputs::with_events`]); plain compiles record the
/// names unvalidated. The names resolve union-wide, **exact-match** (the
/// event dimension's names are flat — no package, no qualified spelling;
/// uniqueness within one contract is the `.evt` compile's concern), and
/// pool across every provided model (a host passes all of the
/// application's `.evt` artifacts — the rule-10 shape). An unknown
/// reference errors with the `phero_diagnostics::dmn` code prefixed onto
/// the message (the rule-17 shape) and a did-you-mean help line naming
/// the declared set.
///
/// There is no version-pin dimension here: an `EventRef` carries the
/// contract identity only (the `.evt` events' `version` metadata is the
/// downstream envelope's concern, never a design-side resolution input).
pub(crate) fn rule_23_validate_emission_links(
    emission_checks: &[EmissionCheck<'_>],
    events: &[(String, phero_ir::events::EventModel)],
) -> Vec<Diagnostic> {
    let mut local: Vec<Diagnostic> = Vec::new();
    // An empty bucket means no event contracts were provided at all —
    // the plain compiles' behavior exactly. A *non-empty* slice whose
    // models declare nothing still validates (everything is unknown).
    if events.is_empty() {
        return local;
    }
    let declared: BTreeSet<String> = events
        .iter()
        .flat_map(|(_, model)| model.events.iter().map(|event| event.name.clone()))
        .collect();
    for check in emission_checks {
        if resolve_emitted_event(check.name.text.as_str(), events).is_none() {
            let help = if declared.is_empty() {
                "the event contracts declare no events".to_string()
            } else {
                format!(
                    "the event contracts declare: {}",
                    declared.iter().cloned().collect::<Vec<_>>().join(", ")
                )
            };
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_OPERATION_EMITTED_EVENT} unknown event '{}' emitted by {}",
                        check.name.text, check.context
                    ),
                    Some(check.name.span),
                )
                .with_help(help)
                .with_suggestion(&check.name.text, &declared),
            );
        }
    }
    local
}

/// Resolves one emitted-event name against a `(path, EventModel)` bucket:
/// the **path** of the first model (in bucket order — the decision-link
/// no-pin precedence) whose events declare the name, `None` when no
/// provided contract declares it. The same lookup both validation
/// (rule 23) and the resolved-companion fill (the DD1 post-pass) run.
pub(crate) fn resolve_emitted_event<'a>(
    name: &str,
    events: &'a [(String, phero_ir::events::EventModel)],
) -> Option<&'a str> {
    events
        .iter()
        .find(|(_, model)| model.events.iter().any(|event| event.name == name))
        .map(|(path, _)| path.as_str())
}

/// Lowers a parsed `version` pin into the wire artifact (pherolang#154):
/// the surface spelling maps one-to-one onto the shared
/// [`phero_ir::dmn::VersionPin`].
pub(crate) fn lower_version_pin(pin: &dsl::DddVersionPin) -> VersionPin {
    match pin {
        dsl::DddVersionPin::Compatible => VersionPin::Compatible,
        dsl::DddVersionPin::Exact(value) => VersionPin::Exact(value.clone()),
    }
}

/// The help line naming the strict versions a service's candidates
/// declare: `the decision models provide it at: 1.5.0, 2.0.0`, or the
/// none-declared wording when the candidates carry no parseable version.
pub(crate) fn available_versions_help(available: &[String]) -> String {
    if available.is_empty() {
        "the models providing it carry no strict \"X.Y.Z\" version metadata".to_string()
    } else {
        format!(
            "the decision models provide it at: {}",
            available.join(", ")
        )
    }
}

/// The outcome of resolving one decision-service reference against a
/// `(path, DmnModel)` bucket (pherolang#154): rule 17 and the `.cmmn`
/// decision-task check map the variants to their own diagnostics (the
/// `E0250`-shaped codes on the design side, the `driver.cmmn` band on the
/// case side).
pub(crate) enum DecisionResolution<'a> {
    /// The reference resolved to one model's service.
    Resolved {
        /// The model providing the service.
        model: &'a phero_ir::dmn::DmnModel,
        /// The resolved service declaration.
        service: &'a phero_ir::dmn::DecisionService,
        /// The bucket path the providing model was supplied under — the
        /// identity the resolved companions record as `contract`.
        path: &'a str,
    },
    /// No provided model declares the service — the unknown-reference
    /// shape (E0250 on the design side), fired for pinned references too.
    Unknown,
    /// The service is declared but no candidate declares the pinned
    /// version; `available` lists the strict versions the same-name
    /// candidates do declare (sorted, deduplicated).
    VersionMiss {
        /// The pin as written.
        pin: String,
        /// The candidates' declared strict versions.
        available: Vec<String>,
    },
    /// The selection is ambiguous: two or more models declare the same
    /// version — the exact pin's match set, or the `compatible`
    /// selection's tie at the top version. `paths` lists every declaring
    /// model's bucket path, in bucket order.
    Ambiguous {
        /// The version the candidates share, as the first declaring
        /// candidate wrote it.
        version: String,
        /// The declaring models' bucket paths.
        paths: Vec<String>,
    },
    /// A `compatible` pin whose candidates all carry a `version` metadata
    /// that is absent or not strict `X.Y.Z` — nothing can be selected.
    NoUsableVersion,
}

/// Parses a **strict** `X.Y.Z` version — the shared
/// [`phero_ir::version::strict_version`]. The `.dmn` surface keeps
/// `version` metadata permissive (a free string), and strictness applies
/// only when a pin joins against it.
pub(crate) fn strict_version(text: &str) -> Option<(u64, u64, u64)> {
    phero_ir::version::strict_version(text)
}

/// The model's declared `version` metadata, when any (the metadata is a
/// singleton per model — rule 3 — so the first entry wins).
pub(crate) fn declared_version(model: &phero_ir::dmn::DmnModel) -> Option<&str> {
    model
        .metadata
        .iter()
        .find(|metadata| metadata.kind == phero_ir::dmn::MetadataKind::Version)
        .map(|metadata| metadata.value.as_str())
}

/// The shared decision-service resolver (pherolang#154): resolves an
/// authored reference (a bare name or a dotted qualified name — both read
/// by their **last segment**, the rule-17 convention) against the
/// `(path, DmnModel)` bucket the host provides, honoring the reference's
/// optional [`dsl::DddVersionPin`]. The `.ddd` rule-17 validation and the
/// `.cmmn` decision-task check both resolve through this core, so the two
/// surfaces share one semantics:
///
/// - **No pin** — the name exists in the union of the provided models'
///   services; the first model declaring it wins (the bucket order, the
///   pre-pin behavior). Unknown names are [`DecisionResolution::Unknown`].
/// - **Exact** (`version "X.Y.Z"`) — the candidates are the same-name
///   services; exactly the candidates whose model declares the pinned
///   version (both parsed strictly as `X.Y.Z` and compared as versions)
///   survive. Zero matches are [`DecisionResolution::VersionMiss`] (the
///   help names the versions the bucket does declare); two or more are
///   [`DecisionResolution::Ambiguous`] (naming every declaring model).
/// - **Compatible** (`version compatible`) — the candidates with a
///   parseable version participate; the selection is the **highest semver
///   in the highest major present** (a deterministic total order). A
///   candidate whose `version` metadata is absent or not strict `X.Y.Z`
///   cannot participate: when *no* candidate can,
///   [`DecisionResolution::NoUsableVersion`]; when two or more tie at the
///   selected version, [`DecisionResolution::Ambiguous`].
///
/// An empty bucket resolves every reference as
/// [`DecisionResolution::Unknown`] (the callers short-circuit that to the
/// unvalidated lowering — the plain-compile behavior).
pub(crate) fn resolve_decision_service<'a>(
    authored: &str,
    pin: Option<&dsl::DddVersionPin>,
    decisions: &'a [(String, phero_ir::dmn::DmnModel)],
) -> DecisionResolution<'a> {
    let name = authored.rsplit('.').next().unwrap_or_default();
    // The same-name candidates, in bucket order: one service per model
    // (service names are unique per model — the `.dmn` rule 2), each with
    // its declared version metadata split into the raw display text and
    // the strict parse.
    type Candidate<'a> = (
        &'a str,
        &'a phero_ir::dmn::DmnModel,
        &'a phero_ir::dmn::DecisionService,
        Option<(&'a str, (u64, u64, u64))>,
    );
    let candidates: Vec<Candidate<'a>> = decisions
        .iter()
        .filter_map(|(path, model)| {
            model
                .services
                .iter()
                .find(|service| service.name == name)
                .map(|service| {
                    let version = declared_version(model)
                        .and_then(|text| strict_version(text).map(|parsed| (text, parsed)));
                    (path.as_str(), model, service, version)
                })
        })
        .collect();
    let Some(&(path, model, service, _)) = candidates.first() else {
        return DecisionResolution::Unknown;
    };
    let Some(pin) = pin else {
        return DecisionResolution::Resolved {
            model,
            service,
            path,
        };
    };
    match pin {
        dsl::DddVersionPin::Exact(value) => {
            // A pin that is not strict `X.Y.Z` names no version any model
            // can declare — the miss path, with the pin echoed so the
            // typo is visible.
            let pinned = strict_version(value);
            let matched: Vec<&Candidate<'a>> = candidates
                .iter()
                .filter(|(_, _, _, version)| version.as_ref().map(|(_, parsed)| *parsed) == pinned)
                .collect();
            match matched.as_slice() {
                [] => DecisionResolution::VersionMiss {
                    pin: value.clone(),
                    available: available_versions(&candidates),
                },
                [only] => DecisionResolution::Resolved {
                    model: only.1,
                    service: only.2,
                    path: only.0,
                },
                _ => DecisionResolution::Ambiguous {
                    version: value.clone(),
                    paths: matched.iter().map(|only| only.0.to_string()).collect(),
                },
            }
        }
        dsl::DddVersionPin::Compatible => {
            // Only candidates carrying a parseable version participate;
            // the selection is the highest semver in the highest major
            // present (a deterministic total order).
            let Some(&(_, _, _, Some((raw, top)))) = candidates
                .iter()
                .max_by_key(|(_, _, _, version)| version.map(|(_, parsed)| parsed))
            else {
                return DecisionResolution::NoUsableVersion;
            };
            let tied: Vec<&Candidate<'a>> = candidates
                .iter()
                .filter(|(_, _, _, version)| version.is_some_and(|(_, parsed)| parsed == top))
                .collect();
            if tied.len() > 1 {
                return DecisionResolution::Ambiguous {
                    version: raw.to_string(),
                    paths: tied.iter().map(|only| only.0.to_string()).collect(),
                };
            }
            let only = tied[0];
            DecisionResolution::Resolved {
                model: only.1,
                service: only.2,
                path: only.0,
            }
        }
    }
}

/// One same-name candidate for a pinned reference: its model path, the
/// model, the declared service, and the model's strictly parsed version
/// (when the metadata parses).
type ServiceCandidate<'a> = (
    &'a str,
    &'a phero_ir::dmn::DmnModel,
    &'a phero_ir::dmn::DecisionService,
    Option<(&'a str, (u64, u64, u64))>,
);

/// The strict versions a service's candidates declare, sorted and
/// deduplicated, rendered for the E0252 help line (`1.5.0`, `2.0.0`).
fn available_versions(candidates: &[ServiceCandidate<'_>]) -> Vec<String> {
    let mut versions: Vec<String> = candidates
        .iter()
        .filter_map(|(_, _, _, version)| {
            version.map(|(_, (major, minor, patch))| format!("{major}.{minor}.{patch}"))
        })
        .collect();
    versions.sort();
    versions.dedup();
    versions
}

/// Issue pherolang#176 — the explicit transition binding of a delegated
/// service operation. The binding is legal only on a delegation to a
/// repository `save` **of this module** (rule 8's own errors cover the
/// rest, and this check stays silent there — no cascade), or on a body
/// operation, whose `=> <Repository>` receiver is the record it saves
/// (pherolang#527: a composite's step moves its record through the
/// machine; `delegated` is `None` there). The machine is
/// the one bound to the repository's designed class, the trigger must be
/// one the machine declares (an explicit `via` name or a bare arrow's
/// derived name; a name both explicit and derived is ambiguous), and a
/// multi-machine module requires the enum-type qualifier. Returns the
/// binding as authored (the artifact keeps the names exactly as written)
/// and, through `pin`, the machine's class the binding resolved to — the
/// op's own-record condition scope (issue pherolang#180's joint shape).
#[allow(clippy::too_many_arguments)]
fn lower_transition<'a>(
    binding: &dsl::DddTransitionRef,
    op: &dsl::DddServiceOp,
    service: &dsl::DddService,
    module: &dsl::DddModule,
    target: &str,
    delegated: Option<&str>,
    machines: &'a MachineScopes,
    repository_scopes: &'a [RepositoryScope],
    local: &mut Vec<Diagnostic>,
) -> (Option<TransitionRef>, Option<&'a (String, String)>) {
    let context = format!(
        "operation '{}' of service '{}'",
        op.name.text, service.name.text
    );
    // The binding's machine is the one bound to the target repository's
    // designed class; anything else the delegation gets wrong is rule 8's
    // finding (unknown target, cross-module repository) — and an unknown
    // body receiver is E0359's — stay silent.
    let Some(scope) = repository_scopes.iter().find(|scope| scope.name == target) else {
        return (None, None);
    };
    if let Some(operation) = delegated.filter(|operation| *operation != "save") {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_TRANSITION_NOT_SAVE} transition on {context}, which delegates to \
                     repository '{target}.{operation}'; only a `save` delegation carries a \
                     transition"
                ),
                Some(binding.span),
            )
            .with_help("delegate with `name => <Repository>.save` and bind the transition there"),
        );
        return (None, None);
    }
    let Some(machine) = machines.machine_of_class(&scope.class) else {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_UNKNOWN_TRANSITION_TRIGGER} unknown transition trigger '{}' on \
                     {context}: the design of '{}' (repository '{target}') carries no \
                     machine to bind",
                    trigger_spelling(binding),
                    scope.class.1
                ),
                Some(binding.span),
            )
            .with_help(
                "a transition binding fires a state-machine transition; give the \
                 design a `machine` block first",
            ),
        );
        return (None, None);
    };
    // Multi-machine modules must qualify the machine by its enum type name.
    match (&binding.machine, machines.is_multi_machine()) {
        (None, true) => {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_TRANSITION_QUALIFIER_REQUIRED} transition on {context} has no \
                         machine qualifier; module '{}' carries {} machine-bearing designs",
                        module.name.text,
                        machines.machines.len()
                    ),
                    Some(binding.span),
                )
                .with_help(format!(
                    "qualify as `<EnumType>.<Trigger>` — the machine bound to \
                     repository '{target}' is '{}: {}'",
                    machine.field, machine.enum_type.1
                )),
            );
            return (None, None);
        }
        (Some(qualifier), _) if qualifier.text != machine.enum_type.1 => {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_TRANSITION_TRIGGER} unknown transition trigger '{}' on \
                         {context}: the machine bound to repository '{target}' is '{}: {}', \
                         not '{}'",
                        trigger_spelling(binding),
                        machine.field,
                        machine.enum_type.1,
                        qualifier.text
                    ),
                    Some(binding.span),
                )
                .with_help(format!(
                    "qualify as `{}.{}`, or drop the qualifier — the qualifier names \
                     the machine's enum type",
                    machine.enum_type.1, binding.trigger.text
                )),
            );
            return (None, None);
        }
        _ => {}
    }
    // The trigger must be one the machine declares, and unambiguously so.
    let trigger = &binding.trigger.text;
    let explicit = machine.explicit_triggers.contains(trigger);
    let derived = machine.derived_triggers.contains(trigger);
    if explicit && derived {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_UNKNOWN_TRANSITION_TRIGGER} transition trigger '{trigger}' on \
                     {context} is ambiguous: it is both declared via `via` and derived \
                     from a bare arrow of machine '{}'",
                    machine.field
                ),
                Some(binding.span),
            )
            .with_help(
                "rename the `via` trigger or the bare arrow's target state, then \
                 bind the spelling you mean",
            ),
        );
        return (None, None);
    }
    if !explicit && !derived {
        let declared = machine.trigger_names();
        let help = if declared.is_empty() {
            format!(
                "the machine '{}' declares no triggers; add `via` triggers or bare \
                 arrows first",
                machine.field
            )
        } else {
            format!("the machine declares: {}", declared.join(", "))
        };
        local.push(
            Diagnostic::error(
                format!(
                    "{E_UNKNOWN_TRANSITION_TRIGGER} unknown transition trigger '{trigger}' \
                     on {context}",
                ),
                Some(binding.span),
            )
            .with_help(help)
            .with_suggestion(trigger, &declared),
        );
        return (None, None);
    }
    // Resolved: the binding lowers as authored, and pins the machine's
    // class as the op's own-record condition scope.
    (
        Some(
            TransitionRef::new(binding.trigger.text.clone()).with_machine(
                binding
                    .machine
                    .as_ref()
                    .map(|qualifier| qualifier.text.clone()),
            ),
        ),
        Some(&scope.class),
    )
}

/// The spelled form of a transition binding for messages: `Submit`, or
/// `PayRunStatus.Submit` when qualified.
fn trigger_spelling(binding: &dsl::DddTransitionRef) -> String {
    match &binding.machine {
        Some(qualifier) => format!("{}.{}", qualifier.text, binding.trigger.text),
        None => binding.trigger.text.clone(),
    }
}

/// Stage 4 — one module's services: rule 2 on service and operation names,
/// rule 7 on declared signatures, the `when` conditions of every operation
/// under the module's condition scope (machine states, machine fields,
/// injected repositories — issue pherolang#180) with their resolved paths
/// lowered into the artifact, and the queues for the deferred validations
/// (capabilities → rule 10, delegations → rule 8, injects → rule 9,
/// decision links → rule 17). Returns the lowered services and the stage's
/// diagnostics.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_module_services<'a>(
    module: &'a dsl::DddModule,
    design_source: &str,
    packages: &[DomainPackage],
    base: Option<&str>,
    machines: &MachineScopes,
    service_self: Option<(String, String)>,
    repository_scopes: &[RepositoryScope],
    union: Option<&phero_ir::Model>,
    expr_context: Option<&phero_expr::TypeContext>,
    prep: &DesignPrep,
    error_table: &ErrorTable,
    events: &[(String, phero_ir::events::EventModel)],
    registries: &mut Registries<'a>,
) -> (Vec<Service>, Vec<Diagnostic>) {
    let mut local: Vec<Diagnostic> = Vec::new();
    let mut services_out = Vec::new();
    for service in &module.services {
        // Rule 2 — service names are unique application-wide.
        if registries
            .services
            .iter()
            .any(|(name, _)| *name == service.name.text)
        {
            local.push(
                Diagnostic::error(
                    format!("duplicate service '{}'", service.name.text),
                    Some(service.name.span),
                )
                .numbered(E_DUPLICATE_DESIGN_NAME)
                .with_help(format!(
                    "'{}' is already declared in this application",
                    service.name.text
                )),
            );
        }

        let mut ops: Vec<String> = Vec::new();
        let mut operations = Vec::new();
        // The service's injected repositories (issue pherolang#180): the
        // condition paths' first segments resolve against these, bound as
        // class-typed roots for the type check.
        let injections: Vec<(String, (String, String))> = service
            .dependencies
            .iter()
            .filter_map(|dependency| {
                repository_scopes
                    .iter()
                    .find(|scope| scope.name == dependency.text)
                    .map(|scope| (dependency.text.clone(), scope.class.clone()))
            })
            .collect();
        let dependency_names: Vec<String> = service
            .dependencies
            .iter()
            .map(|dependency| dependency.text.clone())
            .collect();
        for op in &service.operations {
            // Rule 2 — operation names are unique within one service.
            if ops.contains(&op.name.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "duplicate operation '{}' in service '{}'",
                            op.name.text, service.name.text
                        ),
                        Some(op.name.span),
                    )
                    .numbered(E_DUPLICATE_DESIGN_NAME)
                    .with_help(format!(
                        "'{}' is already declared in this service",
                        op.name.text
                    )),
                );
            } else {
                ops.push(op.name.text.clone());
            }

            let capabilities: Vec<String> = op
                .capabilities
                .iter()
                .map(|name| name.text.clone())
                .collect();
            // The emitted event names lower as authored (loosely coupled:
            // an empty `.evt` bucket lowers them unchecked — existence
            // resolves in rule 23 when the bucket is provided, coverage in
            // the union integrity pass). Each name queues an emission
            // check beside its lowering.
            let emits: Vec<String> = op
                .emits
                .iter()
                .map(|emit| emit.event.text.clone())
                .collect();
            for emit in &op.emits {
                registries.emission_checks.push(EmissionCheck {
                    context: format!(
                        "operation '{}' of service '{}'",
                        op.name.text, service.name.text
                    ),
                    name: &emit.event,
                });
            }
            // The producer contract (EV3, epic pherolang#381): every emitting
            // operation carries the one fixed save/outbox block.
            let emission = (!emits.is_empty()).then(EmissionContract::outbox);
            // The invoked decision services lower as their last segment
            // (the resolution universe's spelling — rule 17); the pinned
            // entries also lower their `version` pins (pherolang#154), each
            // named by the same last-segment spelling.
            let invokes: Vec<String> = op
                .invokes
                .iter()
                .map(|entry| entry.name.segments.last().unwrap().text.clone())
                .collect();
            let decision_pins: Vec<DecisionPin> = op
                .invokes
                .iter()
                .filter_map(|entry| {
                    entry.pin.as_ref().map(|pin| DecisionPin {
                        name: entry.name.segments.last().unwrap().text.clone(),
                        pin: lower_version_pin(pin),
                    })
                })
                .collect();
            for capability in &op.capabilities {
                registries.capability_checks.push(CapabilityCheck {
                    context: format!(
                        "operation '{}' of service '{}'",
                        op.name.text, service.name.text
                    ),
                    capability,
                });
            }
            for name in &op.invokes {
                registries.decision_checks.push(DecisionCheck {
                    site: DecisionSite::Invoked,
                    context: format!(
                        "operation '{}' of service '{}'",
                        op.name.text, service.name.text
                    ),
                    name: &name.name,
                    pin: name.pin.as_ref(),
                });
            }
            // The `throws` vocabulary (DD7): resolved against the error
            // table — application scope, the module's private declarations,
            // and the prelude.
            let op_context = format!(
                "operation '{}' of service '{}'",
                op.name.text, service.name.text
            );
            let throws: Vec<ErrorRef> = op
                .throws
                .iter()
                .filter_map(|name| {
                    error_table.resolve_throw(name, &module.name.text, &op_context, &mut local)
                })
                .collect();

            if op.is_composite() {
                // A composite (pherolang#525): the steps lower by name here;
                // their resolution, the bindings, the throws superset, and
                // the emissions (bound against the steps' returned records)
                // need every service's lowered signature, so the deferred
                // pass (`ddd::composites`) completes them.
                super::composites::refuse_composite_clauses(op, &op_context, &mut local);
                let mut lowered = ServiceOperation::new(op.name.text.clone())
                    .with_protected(op.is_protected)
                    .with_emits(emits)
                    .with_throws(throws.clone())
                    .with_steps(super::composites::authored_steps(op));
                lowered.capabilities = capabilities;
                lowered.emission = emission;
                operations.push(lowered);
                registries
                    .composite_checks
                    .push(super::composites::CompositeCheck {
                        module: module.name.text.clone(),
                        service: service.name.text.clone(),
                        op,
                        context: op_context,
                        injected: dependency_names.clone(),
                        throws: throws
                            .iter()
                            .map(|reference| reference.name.clone())
                            .collect(),
                    });
            } else if let Some(delegation) = &op.delegation {
                // Delegated operations copy the target's signature
                // conceptually; consumers resolve it through
                // `delegation`, so no return type or parameters lower.
                // Issue pherolang#176 — the explicit transition binding,
                // checked against the target repository's designed machine;
                // a resolved binding pins the machine's class as the op's
                // own-record condition scope (the multi-machine relaxation's
                // joint shape with issue pherolang#180).
                let (transition, pin) = match &op.transition {
                    Some(binding) => lower_transition(
                        binding,
                        op,
                        service,
                        module,
                        &delegation.target.full_name(),
                        Some(&delegation.operation.text),
                        machines,
                        repository_scopes,
                        &mut local,
                    ),
                    None => (None, None),
                };
                // The emissions (EV2 + payload, epic pherolang#381): the own
                // record is the delegation target repository's designed class
                // (the transition pin when one resolved).
                let target_name = delegation.target.full_name();
                let own_record = pin.or_else(|| {
                    repository_scopes
                        .iter()
                        .find(|scope| scope.name == target_name)
                        .map(|scope| &scope.class)
                });
                let decision_refs = lower_invocations(
                    &op.invokes,
                    &InvocationScope {
                        context: &op_context,
                        own_record,
                        union,
                        source: design_source,
                    },
                    &mut registries.invocations,
                    &mut local,
                );
                let emitted_refs = lower_emissions(
                    op,
                    op.transition.as_ref(),
                    transition.is_some(),
                    &EmissionScope {
                        source: design_source,
                        label: &op_context,
                        params: &[],
                        own_record,
                        union,
                        context: expr_context,
                        events,
                    },
                    &mut local,
                );
                let self_class = pin.or(service_self.as_ref());
                let condition_text_out = op
                    .condition
                    .map(|span| crate::conditions::when_interior(design_source, span).to_string());
                let condition_paths = op
                    .condition
                    .map(|condition| {
                        check_condition(
                            design_source,
                            condition,
                            ConditionCheck {
                                label: format!(
                                    "operation '{}' of service '{}'",
                                    op.name.text, service.name.text
                                ),
                                module: &module.name.text,
                                self_class,
                                scopes: machines,
                                injections: &injections,
                                dependencies: &dependency_names,
                                union,
                                context: expr_context,
                                params: &[],
                                root: None,
                            },
                            &mut local,
                        )
                    })
                    .unwrap_or_default();
                operations.push(ServiceOperation {
                    name: op.name.text.clone(),
                    return_type: None,
                    return_multiplicity: None,
                    params: Vec::new(),
                    delegation: Some(Delegation {
                        target: delegation.target.full_name(),
                        // The resolved target identity (DD1) needs the
                        // completed registries: the post-pass fills it.
                        target_ref: None,
                        operation: delegation.operation.text.clone(),
                    }),
                    is_protected: op.is_protected,
                    capabilities,
                    // The resolved companions (DD1) need the completed
                    // registries and the provided artifact buckets: the
                    // post-pass fills them (`ddd::links`).
                    capability_refs: Vec::new(),
                    emits,
                    emitted_refs,
                    emission,
                    invokes,
                    // The authored per-call clauses (pherolang#512); the
                    // post-pass (`ddd::links`) fills the resolved members.
                    decision_refs,
                    decision_pins,
                    condition: condition_text_out,
                    condition_paths,
                    transition,
                    child_scope: None,
                    throws: throws.clone(),
                    bodies: Default::default(),
                    body_receiver: None,
                    steps: Vec::new(),
                });
                registries.delegation_checks.push(DelegationCheck {
                    module: module.name.text.clone(),
                    context: op_context,
                    delegation,
                    throws: throws
                        .iter()
                        .map(|reference| reference.name.clone())
                        .collect(),
                });
            } else {
                // Rule 7 — declared signatures type-check against the
                // domain model.
                let (return_type, return_multiplicity) = op
                    .return_type
                    .as_ref()
                    .map(|type_ref| {
                        signature_type(
                            type_ref,
                            op.multiplicity.as_ref(),
                            packages,
                            base,
                            &prep.dto_names,
                            &mut local,
                        )
                    })
                    .map_or((None, None), |(type_, mult)| (Some(type_), mult));
                let params: Vec<DddParam> = op
                    .params
                    .iter()
                    .map(|param| {
                        let (type_, multiplicity) = signature_type(
                            &param.type_ref,
                            param.multiplicity.as_ref(),
                            packages,
                            base,
                            &prep.dto_names,
                            &mut local,
                        );
                        record_dto_param(
                            registries,
                            format!(
                                "operation '{}' of service '{}'",
                                op.name.text, service.name.text
                            ),
                            &param.name.text,
                            &type_,
                            param.type_ref.span,
                        );
                        DddParam::new(param.name.text.clone(), type_)
                            .with_multiplicity(multiplicity)
                    })
                    .collect();
                let condition_text_out = op
                    .condition
                    .map(|span| crate::conditions::when_interior(design_source, span).to_string());
                let condition_paths = op
                    .condition
                    .map(|condition| {
                        check_condition(
                            design_source,
                            condition,
                            ConditionCheck {
                                label: format!(
                                    "operation '{}' of service '{}'",
                                    op.name.text, service.name.text
                                ),
                                module: &module.name.text,
                                self_class: service_self.as_ref(),
                                scopes: machines,
                                injections: &injections,
                                dependencies: &dependency_names,
                                union,
                                context: expr_context,
                                params: &[],
                                root: None,
                            },
                            &mut local,
                        )
                    })
                    .unwrap_or_default();
                // Issue pherolang#176 — a transition binding is legal only on
                // a delegation to a repository `save`, or (pherolang#527) on
                // a body operation, bound to its `=>` receiver repository's
                // machine; a body-less declared operation carries none.
                let mut transition = None;
                if let (Some(binding), Some(receiver), true) =
                    (&op.transition, &op.body_receiver, op.body.is_some())
                {
                    transition = lower_transition(
                        binding,
                        op,
                        service,
                        module,
                        &receiver.text,
                        None,
                        machines,
                        repository_scopes,
                        &mut local,
                    )
                    .0;
                } else if let Some(binding) = &op.transition {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_TRANSITION_NOT_SAVE} transition on operation '{}' of \
                                 service '{}', which declares its own signature and no \
                                 body; a transition binds a delegation to a repository \
                                 `save`, or a body operation to its `=>` receiver's machine",
                                op.name.text, service.name.text
                            ),
                            Some(binding.span),
                        )
                        .with_help(
                            "delegate with `name => <Repository>.save`, or give the operation \
                             a body (`=> <Repository> { … }`), and bind the transition there",
                        ),
                    );
                }
                // The emissions (epic pherolang#381): a declared operation
                // binds no transition; its own record is a body's `=>`
                // receiver class, else the single-valued domain class it
                // returns — the record the operation produces.
                let returned_class = match (&return_type, &return_multiplicity) {
                    (
                        Some(DddTypeRef::Domain(phero_ir::TypeRef::Class { package, name })),
                        mult,
                    ) if !mult.as_ref().is_some_and(|m| m.is_many()) => {
                        Some((package.clone(), name.clone()))
                    }
                    _ => None,
                };
                let receiver_class = op
                    .body_receiver
                    .as_ref()
                    .and_then(|receiver| {
                        repository_scopes
                            .iter()
                            .find(|scope| scope.name == receiver.text)
                            .map(|scope| &scope.class)
                    })
                    .or(returned_class.as_ref());
                let decision_refs = lower_invocations(
                    &op.invokes,
                    &InvocationScope {
                        context: &op_context,
                        own_record: receiver_class,
                        union,
                        source: design_source,
                    },
                    &mut registries.invocations,
                    &mut local,
                );
                let emitted_refs = lower_emissions(
                    op,
                    None,
                    false,
                    &EmissionScope {
                        source: design_source,
                        label: &op_context,
                        params: &params,
                        own_record: receiver_class,
                        union,
                        context: expr_context,
                        events,
                    },
                    &mut local,
                );
                operations.push(ServiceOperation {
                    name: op.name.text.clone(),
                    return_type,
                    return_multiplicity,
                    params,
                    delegation: None,
                    is_protected: op.is_protected,
                    capabilities,
                    // The resolved companions (DD1) need the completed
                    // registries and the provided artifact buckets: the
                    // post-pass fills them (`ddd::links`).
                    capability_refs: Vec::new(),
                    emits,
                    emitted_refs,
                    emission,
                    invokes,
                    // The authored per-call clauses (pherolang#512); the
                    // post-pass (`ddd::links`) fills the resolved members.
                    decision_refs,
                    decision_pins,
                    condition: condition_text_out,
                    condition_paths,
                    transition,
                    child_scope: None,
                    throws,
                    bodies: Default::default(),
                    body_receiver: None,
                    steps: Vec::new(),
                });
            }
        }

        for dependency in &service.dependencies {
            registries.inject_checks.push(InjectCheck { dependency });
        }
        for dependency in &service.decision_dependencies {
            registries.decision_checks.push(DecisionCheck {
                site: DecisionSite::Injected,
                context: format!("service '{}'", service.name.text),
                name: &dependency.name,
                pin: dependency.pin.as_ref(),
            });
        }

        if !registries
            .services
            .iter()
            .any(|(name, _)| *name == service.name.text)
        {
            registries.services.push((
                service.name.text.clone(),
                ServiceEntry {
                    module: module.name.text.clone(),
                    ops,
                    op_throws: operations
                        .iter()
                        .map(|operation| {
                            (
                                operation.name.clone(),
                                operation
                                    .throws
                                    .iter()
                                    .map(|reference| reference.name.clone())
                                    .collect(),
                            )
                        })
                        .collect(),
                    op_shapes: service
                        .operations
                        .iter()
                        .map(|op| (op.name.text.clone(), super::composites::OpShape::of(op)))
                        .collect(),
                },
            ));
        }
        services_out.push(Service {
            name: service.name.text.clone(),
            description: service.doc.clone(),
            operations,
            dependencies: service
                .dependencies
                .iter()
                .map(|name| name.text.clone())
                .collect(),
            // The resolved companions (DD1) need the completed registries:
            // the post-pass fills them (`ddd::links`).
            dependency_refs: Vec::new(),
            // The injected decision services lower as their last segment
            // (the resolution universe's spelling — rule 17); the pinned
            // lines also lower their `version` pins (pherolang#154).
            decision_dependencies: service
                .decision_dependencies
                .iter()
                .map(|entry| entry.name.segments.last().unwrap().text.clone())
                .collect(),
            decision_dependency_refs: Vec::new(),
            decision_dependency_pins: service
                .decision_dependencies
                .iter()
                .filter_map(|entry| {
                    entry.pin.as_ref().map(|pin| DecisionPin {
                        name: entry.name.segments.last().unwrap().text.clone(),
                        pin: lower_version_pin(pin),
                    })
                })
                .collect(),
        });
    }
    (services_out, local)
}
