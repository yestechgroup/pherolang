//! Semantic lowering and validation for `.deploy` deployment sources: the
//! `.deploy` counterpart of [`crate::events`] and [`crate::ddd`].
//!
//! This module is salsa-free; [`compile_deploy_str`](crate::compile_deploy_str)
//! parses via the tracked [`parse_deploy_query`](crate::parse_deploy_query)
//! and calls into [`compile_deploy_file`] directly (there is no domain
//! lowering to memoize — a deployment references pre-compiled design/flow
//! artifacts, not domain texts). The normative contract — entry points,
//! resolution semantics, and the validation rules — is documented on
//! [`compile_deploy_str`](crate::compile_deploy_str).
//!
//! The engine mirrors [`crate::events::compile_evt_file`]: parse
//! diagnostics propagate under the deploy file's path, its own diagnostics
//! are tagged with its path in declaration order, and any error-severity
//! diagnostic drops the artifact.
//!
//! Targets are implementation-provided: the capability, engine, and
//! setting tables below are the closed semantic core the issue-specified
//! "validate before generating" rule runs against. Everything
//! platform-specific (capability names beyond the closed vocabulary,
//! mapping resources, policy expressions) is carried as authored.

use std::collections::{BTreeMap, BTreeSet};

use phero_diagnostics::deploy::{
    E_CAPABILITY_NOT_ON_TARGET, E_CASE_STORE_UNAVAILABLE, E_CONNECTION_TO_LEFT_OUT_COMPONENT,
    E_DUPLICATE_DEPLOY_NAME, E_DUPLICATE_TRANSPORT_BINDING, E_EMPTY_ENV_NAME,
    E_ENGINE_NOT_ON_TARGET, E_INVALID_DEPLOY_TARGET, E_INVALID_SETTING_PATH,
    E_INVALID_SETTING_VALUE, E_OVERRIDE_OF_LEFT_OUT_COMPONENT, E_POLICY_NOT_EVALUATED,
    E_POLICY_VIOLATED, E_UNBOUND_TRANSPORT_CHANNEL, E_UNKNOWN_COMPONENT_BINDING,
    E_UNKNOWN_COMPONENT_KIND, E_UNKNOWN_DEPLOYED_APPLICATION, E_UNKNOWN_DEPLOYED_PROFILE,
    E_UNKNOWN_DEPLOY_COMPONENT, E_UNKNOWN_PLATFORM_CAPABILITY, E_UNKNOWN_SETTING,
    E_UNKNOWN_TRANSPORT, E_UNKNOWN_TRANSPORT_CHANNEL, E_UNSUPPORTED_DEPLOY_IMPORT,
};
use phero_diagnostics::domain::{E_INVALID_CONDITION, E_NON_BOOLEAN_CONDITION};
use phero_ir::ddd::DddModel;
use phero_ir::deploy::{
    ComponentKind, DeployApplication, DeployComponent, DeployConnection, DeployDeployment,
    DeployEnv, DeployMapping, DeployModel, DeployPolicy, DeployProfile, DeploySetting,
    DeployTarget, DeployTransport, DeployValue,
};
use phero_ir::events::EventModel;
use phero_ir::ifml::IfmlModel;
use phero_syntax::ast as dsl;
use phero_syntax::Span;

use crate::conditions::{
    check_condition, ConditionSpanning, ConditionTriage, ConditionWording, LintWording,
    ParseErrorPolicy,
};
use crate::diagnostic::Diagnostic;
use crate::engine_common;
use crate::import_matches;
use crate::pipeline;

/// The component kinds, spelled as [`ComponentKind::from_keyword`] reads them.
const COMPONENT_KINDS: [&str; 6] = [
    "api",
    "worker",
    "database",
    "queue",
    "objectStore",
    "frontend",
];

/// The deployment targets, spelled as [`DeployTarget::from_keyword`] reads them.
const TARGETS: [&str; 4] = [
    "standalone",
    "dockerCompose",
    "kubernetes",
    "cloudflareWorkers",
];

/// The closed capability vocabulary a component's `requires` clause may
/// name (extensible per target implementation, but validated so a typo is
/// an error, not a silently-vacuous requirement).
///
/// This table is also the graph's platform-capability node vocabulary
/// (issue pherolang#262): the semantic graph emits one `platformCapability`
/// node per used word — a name no model file declares — and the editor
/// lands on the first written `requires` mention.
pub const PLATFORM_CAPABILITIES: [&str; 10] = [
    "longRunningProcess",
    "persistentFilesystem",
    "sqlDatabase",
    "container",
    "backgroundWorker",
    "horizontalScaling",
    "edgeExecution",
    "statefulProcess",
    "durableState",
    "timers",
];

/// The capabilities a component requires because the design module it binds
/// **owns cases** (CM5, issue pherolang#429): a case instance outlives a
/// request — it needs a durable case store — and its timer event listeners
/// fire on deadlines — it needs timers. Implied, never authored.
const CASE_HOSTING_CAPABILITIES: [&str; 2] = ["durableState", "timers"];

/// The mapping resources that supply [`CASE_HOSTING_CAPABILITIES`] on a
/// target that does not provide them natively: Cloudflare Durable Objects
/// (transactional storage plus alarms) and Cloudflare Workflows (persisted
/// `step.do` results plus `step.sleepUntil`/`waitForEvent` timeouts —
/// pherolang#478). A `cloudflareWorkers` profile that maps the hosting
/// component's kind to either (`api -> cloudflare.durableObjects`,
/// `api -> cloudflare.workflows`) hosts cases; without one, a cased
/// component is rejected by name.
const CASE_HOSTING_MAPPINGS: [&str; 2] = [DURABLE_OBJECTS_MAPPING, "cloudflare.workflows"];

/// The one mapping that makes `caseStore: durableObjects` hostable: the
/// Durable Objects store needs Durable Objects, whatever else hosts cases.
const DURABLE_OBJECTS_MAPPING: &str = "cloudflare.durableObjects";

/// The mapping through which a `cloudflareWorkers` Worker reaches an
/// external Postgres (pherolang#479): with it — and `storage: external` on
/// the database — `postgres` is a legal engine and case store at the edge.
const HYPERDRIVE_MAPPING: &str = "cloudflare.hyperdrive";

/// The case-store engines (CM5): the database engines plus Durable Objects.
/// Under a Cloudflare Workflows mapping the Workflow instance holds the case
/// state, and `caseStore` names the **projection** store (the read model),
/// which is why `workflows` is deliberately not a store word.
const CASE_STORES: &[&str] = &["sqlite", "postgres", "d1", "durableObjects"];

/// Whether `name` is one of the closed [`PLATFORM_CAPABILITIES`] — the words
/// a `.deploy` `requires` clause may name.
pub fn is_platform_capability(name: &str) -> bool {
    PLATFORM_CAPABILITIES.contains(&name)
}

/// The deploy targets that provide `capability`, in target order. Empty for
/// a word outside the closed vocabulary.
pub fn platform_capability_targets(capability: &str) -> Vec<DeployTarget> {
    [
        DeployTarget::Standalone,
        DeployTarget::DockerCompose,
        DeployTarget::Kubernetes,
        DeployTarget::CloudflareWorkers,
    ]
    .into_iter()
    .filter(|target| target_capabilities(*target).contains(&capability))
    .collect()
}

/// The capabilities each target provides. These tables — not the DSL — are
/// the authority: a target's capabilities are defined by its
/// implementation, never authored in a `.deploy` source.
fn target_capabilities(target: DeployTarget) -> &'static [&'static str] {
    match target {
        DeployTarget::Standalone => &[
            "longRunningProcess",
            "persistentFilesystem",
            "sqlDatabase",
            "backgroundWorker",
            "statefulProcess",
            "durableState",
            "timers",
        ],
        DeployTarget::DockerCompose | DeployTarget::Kubernetes => &[
            "longRunningProcess",
            "persistentFilesystem",
            "sqlDatabase",
            "backgroundWorker",
            "statefulProcess",
            "container",
            "horizontalScaling",
            "durableState",
            "timers",
        ],
        DeployTarget::CloudflareWorkers => &["sqlDatabase", "horizontalScaling", "edgeExecution"],
    }
}

/// The capabilities a component kind intrinsically requires, whatever its
/// settings say.
fn kind_required_capabilities(kind: ComponentKind) -> &'static [&'static str] {
    match kind {
        ComponentKind::Worker => &["longRunningProcess"],
        ComponentKind::Database => &["sqlDatabase"],
        _ => &[],
    }
}

/// The database engines each target can host. A managed/external engine
/// (postgres on the cluster, D1 at the edge) counts as the target hosting
/// it — the check rejects *incompatible* engines rather than enumerating
/// hosting topologies.
fn target_engines(target: DeployTarget) -> &'static [&'static str] {
    match target {
        DeployTarget::Standalone => &["sqlite"],
        DeployTarget::DockerCompose => &["sqlite", "postgres"],
        DeployTarget::Kubernetes => &["postgres"],
        DeployTarget::CloudflareWorkers => &["d1"],
    }
}

/// Whether `profile` admits a database with the effective `settings` running
/// `engine`: the target hosts it natively ([`target_engines`]), or —
/// pherolang#479 — the target is `cloudflareWorkers`, the engine is
/// `postgres`, the database is `storage: external`, and the profile maps
/// `database -> cloudflare.hyperdrive` (a Worker opens no raw TCP pool; it
/// reaches an external Postgres only through Hyperdrive).
fn engine_admitted(
    profile: &DeployProfile,
    settings: &BTreeMap<String, DeployValue>,
    engine: &str,
) -> bool {
    target_engines(profile.target).contains(&engine)
        || (profile.target == DeployTarget::CloudflareWorkers
            && engine == "postgres"
            && effective_word(settings, "storage") == Some("external")
            && profile.mappings.iter().any(|mapping| {
                mapping.kind == ComponentKind::Database && mapping.resource == HYPERDRIVE_MAPPING
            }))
}

/// The engines `target` hosts, for a refusal's help: the native table plus,
/// on `cloudflareWorkers`, the Hyperdrive route to Postgres.
fn engines_help(target: DeployTarget) -> String {
    let native = target_engines(target).join(", ");
    if target == DeployTarget::CloudflareWorkers {
        format!(
            "target '{}' hosts: {native}; postgres only with `storage: external` and a \
             `database -> {HYPERDRIVE_MAPPING}` mapping",
            target.keyword()
        )
    } else {
        format!("target '{}' hosts: {native}", target.keyword())
    }
}

/// The value shape of one setting in a kind's vocabulary.
enum SettingSpec {
    /// An integer setting (`replicas`).
    Int,
    /// A free-text setting (`entrypoint`).
    Text,
    /// A closed word setting (`runtime`, `engine`, ...) with its allowed
    /// values.
    Word(&'static [&'static str]),
}

const CONTAINER_OR_EMBEDDED_OR_WORKER: &[&str] = &["embedded", "container", "worker", "external"];
const CONTAINER_OR_EMBEDDED_OR_EXTERNAL: &[&str] = &["embedded", "container", "external"];
const ENGINES: &[&str] = &["sqlite", "postgres", "d1"];
const STORAGES: &[&str] = &["local", "volume", "external", "managed"];
const SCALINGS: &[&str] = &["singleInstance", "replicated", "autoscaled"];
const FRONTEND_RUNTIMES: &[&str] = &["static", "worker", "container"];

/// The setting vocabulary of one component kind: the closed semantic core.
/// A setting path not listed here (for the component's kind) is an error,
/// and a word value outside its list is an error.
///
/// The operational vocabulary (issue #135) rides the same tables: `port`
/// (an integer listener port, every kind), `health` (a health-check path,
/// the request-processing kinds `api`/`worker`), and `cors` (a
/// comma-separated origin list, the browser-facing kinds `api`/
/// `frontend`). Because the policy universe is built from these tables,
/// typed policies over them (`require (api.port == 18082)`) come free.
fn component_settings(kind: ComponentKind) -> Vec<(&'static str, SettingSpec)> {
    match kind {
        ComponentKind::Api => vec![
            (
                "runtime",
                SettingSpec::Word(CONTAINER_OR_EMBEDDED_OR_WORKER),
            ),
            ("replicas", SettingSpec::Int),
            ("scaling", SettingSpec::Word(SCALINGS)),
            ("port", SettingSpec::Int),
            ("health", SettingSpec::Text),
            ("cors", SettingSpec::Text),
            ("caseStore", SettingSpec::Word(CASE_STORES)),
        ],
        ComponentKind::Worker => vec![
            (
                "runtime",
                SettingSpec::Word(CONTAINER_OR_EMBEDDED_OR_EXTERNAL),
            ),
            ("replicas", SettingSpec::Int),
            ("port", SettingSpec::Int),
            ("health", SettingSpec::Text),
            ("caseStore", SettingSpec::Word(CASE_STORES)),
        ],
        ComponentKind::Database => vec![
            ("engine", SettingSpec::Word(ENGINES)),
            ("storage", SettingSpec::Word(STORAGES)),
            (
                "runtime",
                SettingSpec::Word(CONTAINER_OR_EMBEDDED_OR_EXTERNAL),
            ),
            ("port", SettingSpec::Int),
        ],
        ComponentKind::Queue => vec![
            (
                "runtime",
                SettingSpec::Word(CONTAINER_OR_EMBEDDED_OR_EXTERNAL),
            ),
            ("replicas", SettingSpec::Int),
            ("port", SettingSpec::Int),
        ],
        ComponentKind::ObjectStore => vec![
            ("storage", SettingSpec::Word(STORAGES)),
            ("port", SettingSpec::Int),
        ],
        ComponentKind::Frontend => vec![
            ("runtime", SettingSpec::Word(FRONTEND_RUNTIMES)),
            ("entrypoint", SettingSpec::Text),
            ("port", SettingSpec::Int),
            ("cors", SettingSpec::Text),
        ],
    }
}

/// Lowers and validates one parsed `.deploy` file against the pre-compiled
/// design and flow artifacts its imports resolve to. Returns the
/// deployment artifact (or `None` when any error-severity diagnostic was
/// produced) plus the diagnostics, each tagged with the deploy file's
/// path.
///
/// The engine is four stage passes composed in this exact order — the
/// diagnostic interleave is pinned by `tests/deploy_stages.rs`, and moving
/// a group means moving its stage, never reordering the calls:
///
/// 1. [`stage_imports`] — every import resolves to a provided design or
///    flow (rule 2);
/// 2. [`stage_applications`] — per application, components, settings, env,
///    bindings, and connections (rules 3–6);
/// 3. [`stage_profiles`] — per profile, target, shape-valid defaults,
///    mappings, and the verbatim policy expressions (rule 7);
/// 4. [`stage_deployments`] — per deployment, effective settings
///    (component baselines ⊕ profile defaults ⊕ overrides), capabilities,
///    engines, and policy evaluation (rules 8–11), over the components the
///    deployment does not leave out (rule 15).
///
/// The file-local diagnostics accumulate in `local` in stage order and are
/// appended after the parse diagnostics by the shared engine tail; any
/// error anywhere drops the artifact.
///
/// See [`compile_deploy_str`](crate::compile_deploy_str) for the normative
/// contract.
pub(crate) fn compile_deploy_file(
    path: &str,
    source: &str,
    ast: Option<&dsl::DeployFile>,
    parse_diagnostics: &[Diagnostic],
    designs: &[(String, DddModel)],
    flows: &[(String, IfmlModel)],
    events: &[(String, EventModel)],
) -> (Option<DeployModel>, Vec<(String, Diagnostic)>) {
    let diags: Vec<(String, Diagnostic)> = parse_diagnostics
        .iter()
        .map(|diagnostic| (path.to_string(), diagnostic.clone()))
        .collect();

    let Some(ast) = ast else {
        return (None, diags);
    };

    let mut local: Vec<Diagnostic> = Vec::new();
    let mut model = DeployModel::new();

    stage_imports(path, ast, designs, flows, events, &mut local);
    stage_applications(path, ast, designs, flows, &mut model, &mut local);
    stage_profiles(source, ast, &mut model, &mut local);
    stage_transports(path, ast, events, &mut model, &mut local);
    let cased = cased_components(path, &model, designs);
    stage_deployments(ast, &mut model, &cased, &mut local);

    pipeline::engine_finish(path, local, diags, model)
}

/// Stage 1 — imports (rule 2): every import must name a provided `.ddd`
/// design, `.ifml` flow, or `.evt` contract (exact string or lexical
/// resolution, the `.actor` rule); an import that resolves to some other
/// extension is rejected inside the same per-import pass, so a file mixing
/// missing and unsupported imports keeps the interleaving.
fn stage_imports(
    path: &str,
    ast: &dsl::DeployFile,
    designs: &[(String, DddModel)],
    flows: &[(String, IfmlModel)],
    events: &[(String, EventModel)],
    local: &mut Vec<Diagnostic>,
) {
    let hits: Vec<[bool; 3]> = engine_common::two_bucket_hits(&ast.imports, path, designs, flows)
        .into_iter()
        .zip(&ast.imports)
        .map(|([design, flow], import)| {
            let event = events
                .iter()
                .any(|(provided, _)| import_matches(&import.path, path, provided));
            [design, flow, event]
        })
        .collect();
    let import_diagnostics = engine_common::import_hit_diagnostics(
        &ast.imports,
        &hits,
        Some(
            "imports must name a .ddd design, an .ifml flow, or an .evt contract the host provides",
        ),
        None,
        |import| {
            if !import.path.ends_with(".ddd")
                && !import.path.ends_with(".ifml")
                && !import.path.ends_with(".evt")
            {
                Some(
                    Diagnostic::error(
                        format!(
                            "unsupported import \"{}\" (expected a .ddd design, an .ifml flow, \
                             or an .evt contract)",
                            import.path
                        ),
                        Some(import.span),
                    )
                    .numbered(E_UNSUPPORTED_DEPLOY_IMPORT)
                    .with_help(
                        "a deployment composes .ddd designs and .ifml flows, and binds .evt \
                         channels to transports",
                    ),
                )
            } else {
                None
            }
        },
    );
    local.extend(import_diagnostics);
}

/// Stage 2 — applications: unique names; per application, unique
/// component names, validated kinds/capabilities/settings/env/bindings,
/// and known connection endpoints.
fn stage_applications(
    path: &str,
    ast: &dsl::DeployFile,
    designs: &[(String, DddModel)],
    flows: &[(String, IfmlModel)],
    model: &mut DeployModel,
    local: &mut Vec<Diagnostic>,
) {
    let mut application_names: Vec<(String, Span)> = Vec::new();
    for application in &ast.applications {
        engine_common::register_unique_declared(
            &mut application_names,
            E_DUPLICATE_DEPLOY_NAME,
            &application.name.text,
            application.name.span,
            "application",
            local,
        );

        let mut out = DeployApplication::new(application.name.text.clone());
        // Components keyed by name for connection and setting resolution,
        // with the component-name spans for component-level diagnostics
        // assembled after the AST is gone.
        let mut components: Vec<(String, ComponentKind, Span)> = Vec::new();
        for component in &application.components {
            if components
                .iter()
                .any(|(name, _, _)| *name == component.name.text)
            {
                local.push(
                    Diagnostic::error(
                        format!(
                            "duplicate component '{}' in application '{}'",
                            component.name.text, application.name.text
                        ),
                        Some(component.name.span),
                    )
                    .numbered(E_DUPLICATE_DEPLOY_NAME)
                    .with_help("a component is declared once per application"),
                );
                continue;
            }

            // Rule 3 — the kind must be in the closed vocabulary.
            let kind = match ComponentKind::from_keyword(&component.kind.text) {
                Some(kind) => kind,
                None => {
                    local.push(
                        Diagnostic::error(
                            format!("unknown component kind '{}'", component.kind.text),
                            Some(component.kind.span),
                        )
                        .numbered(E_UNKNOWN_COMPONENT_KIND)
                        .with_help(format!("known kinds: {}", COMPONENT_KINDS.join(", ")))
                        .with_suggestion(&component.kind.text, COMPONENT_KINDS),
                    );
                    continue;
                }
            };

            // Rule 4 — capability names must be in the closed vocabulary.
            for capability in &component.requires {
                if !PLATFORM_CAPABILITIES.contains(&capability.text.as_str()) {
                    local.push(
                        Diagnostic::error(
                            format!("unknown capability '{}'", capability.text),
                            Some(capability.span),
                        )
                        .numbered(E_UNKNOWN_PLATFORM_CAPABILITY)
                        .with_help(format!(
                            "known capabilities: {}",
                            PLATFORM_CAPABILITIES.join(", ")
                        ))
                        .with_suggestion(&capability.text, PLATFORM_CAPABILITIES),
                    );
                }
            }

            // Rule 5 — baseline settings use single-segment paths from the
            // kind's vocabulary.
            let mut seen_settings: Vec<String> = Vec::new();
            let mut settings: Vec<DeploySetting> = Vec::new();
            for setting in &component.settings {
                validate_setting_path_len(&setting.path, 1, local);
                let name = setting.path.segments.last().map(|name| name.text.as_str());
                if let Some(name) = name {
                    if !engine_common::register_unique(
                        &mut seen_settings,
                        E_DUPLICATE_DEPLOY_NAME,
                        name,
                        setting.path.span,
                        format!(
                            "duplicate setting '{}' on component '{}'",
                            name, component.name.text
                        ),
                        Some("a setting is declared once per level"),
                        local,
                    ) {
                        continue;
                    }
                }
                let Some(value) = check_setting_value(&setting.path, &setting.value, kind, local)
                else {
                    continue;
                };
                settings.push(DeploySetting {
                    path: setting.path.full_name(),
                    value,
                });
            }

            // Rule 5b — env entries are opaque strings lowered verbatim
            // (author order kept). Env is deliberately not a setting: it
            // never joins the effective-settings map and is never
            // policy-addressable, so the only checks here are syntactic —
            // an empty or duplicated name on one component.
            let mut seen_env: Vec<String> = Vec::new();
            let mut env_out: Vec<DeployEnv> = Vec::new();
            for entry in &component.env {
                if entry.name.text.is_empty() {
                    local.push(
                        Diagnostic::error("env name must not be empty", Some(entry.name.span))
                            .numbered(E_EMPTY_ENV_NAME)
                            .with_help("env entries are `NAME = \"value\"` pairs"),
                    );
                    continue;
                }
                if !engine_common::register_unique(
                    &mut seen_env,
                    E_DUPLICATE_DEPLOY_NAME,
                    &entry.name.text,
                    entry.name.span,
                    format!(
                        "duplicate env '{}' on component '{}'",
                        entry.name.text, component.name.text
                    ),
                    Some("an env name is declared once per component"),
                    local,
                ) {
                    continue;
                }
                env_out.push(DeployEnv::new(entry.name.text.clone(), entry.value.clone()));
            }

            // Rule 6 — bindings must resolve against the provided
            // artifacts: the path (as written) must be an import of this
            // file, and a `#<Module>` suffix must name a module there.
            let mut designs_out = Vec::new();
            let mut flows_out = Vec::new();
            for binding in &component.designs {
                let resolved = phero_ir::deploy::DesignBinding::parse(&binding.reference);
                if let Some(diagnostic) = check_design_binding(&resolved, path, component, designs)
                {
                    local.push(diagnostic);
                }
                designs_out.push(resolved);
            }
            for binding in &component.flows {
                let resolved = phero_ir::deploy::FlowBinding::parse(&binding.reference);
                if let Some(diagnostic) = check_flow_binding(&resolved, path, component, flows) {
                    local.push(diagnostic);
                }
                flows_out.push(resolved);
            }

            components.push((component.name.text.clone(), kind, component.name.span));
            let mut component_out = DeployComponent::new(component.name.text.clone(), kind);
            component_out.requires = component
                .requires
                .iter()
                .map(|capability| capability.text.clone())
                .collect();
            component_out.settings = settings;
            component_out.env = env_out;
            component_out.designs = designs_out;
            component_out.flows = flows_out;
            out.components.push(component_out);
        }

        for connection in &application.connections {
            for endpoint in [&connection.from, &connection.to] {
                if endpoint.text.is_empty() {
                    continue; // parser recovery; the syntax error fired
                }
                if !components.iter().any(|(name, _, _)| *name == endpoint.text) {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "unknown component '{}' in connection from '{}' to '{}'",
                                endpoint.text, connection.from.text, connection.to.text
                            ),
                            Some(endpoint.span),
                        )
                        .numbered(E_UNKNOWN_DEPLOY_COMPONENT)
                        .with_help(format!(
                            "connections must reference components of application '{}'",
                            application.name.text
                        ))
                        .with_suggestion(
                            &endpoint.text,
                            components.iter().map(|(name, _, _)| name),
                        ),
                    );
                }
            }
            out.connections.push(DeployConnection::new(
                connection.from.text.clone(),
                connection.to.text.clone(),
            ));
        }

        model.applications.push(out);
    }
}

/// Stage 3 — profiles: unique names, a known target, shape-valid defaults,
/// validated mapping kinds. Defaults are application-independent here —
/// their vocabulary validation runs per deployment
/// ([`stage_deployments`], via [`apply_settings`]).
fn stage_profiles(
    source: &str,
    ast: &dsl::DeployFile,
    model: &mut DeployModel,
    local: &mut Vec<Diagnostic>,
) {
    // Profiles: unique names, a known target, shape-valid defaults,
    // validated mapping kinds.
    let mut profile_names: Vec<(String, Span)> = Vec::new();
    for profile in &ast.profiles {
        engine_common::register_unique_declared(
            &mut profile_names,
            E_DUPLICATE_DEPLOY_NAME,
            &profile.name.text,
            profile.name.span,
            "profile",
            local,
        );

        // Rule 7 — a profile selects an implementation-provided target.
        let target = match profile.target.as_ref() {
            Some(target) => match DeployTarget::from_keyword(&target.text) {
                Some(target) => target,
                None => {
                    local.push(
                        Diagnostic::error(
                            format!("unknown deployment target '{}'", target.text),
                            Some(target.span),
                        )
                        .numbered(E_INVALID_DEPLOY_TARGET)
                        .with_help(format!("known targets: {}", TARGETS.join(", ")))
                        .with_suggestion(&target.text, TARGETS),
                    );
                    continue;
                }
            },
            None => {
                local.push(
                    Diagnostic::error(
                        format!("profile '{}' declares no `target:` line", profile.name.text),
                        Some(profile.name.span),
                    )
                    .numbered(E_INVALID_DEPLOY_TARGET)
                    .with_help(
                        "add `target: standalone | dockerCompose | kubernetes | cloudflareWorkers`",
                    ),
                );
                continue;
            }
        };

        let mut profile_out = DeployProfile::new(profile.name.text.clone(), target);

        // Defaults are shape-validated here (two-segment paths, no
        // duplicates); the vocabulary/type validation runs per deployment,
        // against the application the profile is being applied to.
        let mut seen_defaults: Vec<String> = Vec::new();
        for setting in &profile.defaults {
            validate_setting_path_len(&setting.path, 2, local);
            if let Some(full) = Some(setting.path.full_name()) {
                if !engine_common::register_unique(
                    &mut seen_defaults,
                    E_DUPLICATE_DEPLOY_NAME,
                    &full,
                    setting.path.span,
                    format!(
                        "duplicate default '{}' in profile '{}'",
                        full, profile.name.text
                    ),
                    Some("a setting is declared once per level"),
                    local,
                ) {
                    continue;
                }
            }
            profile_out.defaults.push(DeploySetting {
                path: setting.path.full_name(),
                value: setting_value_as_authored(&setting.value),
            });
        }

        for policy in &profile.policies {
            let expression = policy_text(source, &policy.expr);
            let expression = match expression {
                Some(expression) => expression,
                None => continue, // recovery placeholder; the syntax error fired
            };
            profile_out.policies.push(if policy.prohibit {
                DeployPolicy::prohibit(expression)
            } else {
                DeployPolicy::require(expression)
            });
        }

        for mapping in &profile.mappings {
            let kind = match ComponentKind::from_keyword(&mapping.kind.text) {
                Some(kind) => kind,
                None => {
                    local.push(
                        Diagnostic::error(
                            format!("unknown component kind '{}' in mapping", mapping.kind.text),
                            Some(mapping.kind.span),
                        )
                        .numbered(E_UNKNOWN_COMPONENT_KIND)
                        .with_help(format!("known kinds: {}", COMPONENT_KINDS.join(", ")))
                        .with_suggestion(&mapping.kind.text, COMPONENT_KINDS),
                    );
                    continue;
                }
            };
            if mapping.resource.segments.is_empty() {
                continue; // parser recovery; the syntax error fired
            }
            profile_out
                .mappings
                .push(DeployMapping::new(kind, mapping.resource.full_name()));
        }

        model.profiles.push(profile_out);
    }
}

/// The transports each target offers (pherolang#462) — a driver table like
/// [`target_capabilities`], never authored in a `.deploy` source. A
/// target's transports are the brokers its implementation can place a
/// channel on.
fn target_transports(target: DeployTarget) -> &'static [&'static str] {
    match target {
        DeployTarget::Standalone => &["inProcess"],
        DeployTarget::DockerCompose | DeployTarget::Kubernetes => &["kafka", "nats", "rabbitmq"],
        DeployTarget::CloudflareWorkers => &["cloudflare.queues"],
    }
}

/// Stage 3b — transports (rule 14, pherolang#462): each profile's
/// `transports` entries resolve their channel against the imported `.evt`
/// contracts (E0700), bind it once (E0701), on a transport of the
/// profile's target (E0702); a profile that binds any transport warns for
/// every imported channel it leaves unbound (E0703).
fn stage_transports(
    path: &str,
    ast: &dsl::DeployFile,
    events: &[(String, EventModel)],
    model: &mut DeployModel,
    local: &mut Vec<Diagnostic>,
) {
    // Each imported contract as the `.deploy` file wrote it, with its stem
    // (the qualifier) and its channels.
    let contracts: Vec<(&str, String, &EventModel)> = ast
        .imports
        .iter()
        .filter(|import| import.path.ends_with(".evt"))
        .filter_map(|import| {
            events
                .iter()
                .find(|(provided, _)| import_matches(&import.path, path, provided))
                .map(|(_, model)| {
                    let stem = std::path::Path::new(&import.path)
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (import.path.as_str(), stem, model)
                })
        })
        .collect();
    for profile in &ast.profiles {
        let Some(profile_out) = model
            .profiles
            .iter_mut()
            .find(|candidate| candidate.name == profile.name.text)
        else {
            continue; // the profile failed earlier (unknown target); reported there
        };
        let target = profile_out.target;
        let mut bound: Vec<(String, String)> = Vec::new(); // (contract, channel)
        for entry in &profile.transports {
            if entry.channel.segments.is_empty() || entry.transport.segments.is_empty() {
                continue; // parser recovery; the syntax error fired
            }
            let written = entry.channel.full_name();
            let (qualifier, channel) = match entry.channel.segments.as_slice() {
                [only] => (None, only.text.as_str()),
                [qualifier, channel] => (Some(qualifier.text.as_str()), channel.text.as_str()),
                _ => (None, written.as_str()),
            };
            let candidates: Vec<&(&str, String, &EventModel)> = contracts
                .iter()
                .filter(|(_, stem, _)| qualifier.is_none_or(|qualifier| qualifier == stem))
                .filter(|(_, _, model)| model.channels.iter().any(|c| c.name == channel))
                .collect();
            let contract = match candidates.as_slice() {
                [one] => one.0,
                [] => {
                    let known: std::collections::BTreeSet<String> = contracts
                        .iter()
                        .flat_map(|(_, _, model)| model.channels.iter().map(|c| c.name.clone()))
                        .collect();
                    let help = if contracts.is_empty() {
                        "import the .evt contract that declares the channel".to_string()
                    } else {
                        format!(
                            "the imported contracts declare: {}",
                            known.iter().cloned().collect::<Vec<_>>().join(", ")
                        )
                    };
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_TRANSPORT_CHANNEL} unknown channel '{written}' in \
                                 transports of profile '{}'",
                                profile.name.text
                            ),
                            Some(entry.channel.span),
                        )
                        .with_help(help)
                        .with_suggestion(channel, &known),
                    );
                    continue;
                }
                several => {
                    let stems: Vec<&str> =
                        several.iter().map(|(_, stem, _)| stem.as_str()).collect();
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_TRANSPORT_CHANNEL} ambiguous channel '{written}' in \
                                 transports of profile '{}'",
                                profile.name.text
                            ),
                            Some(entry.channel.span),
                        )
                        .with_help(format!(
                            "qualify it with its contract: {}",
                            stems
                                .iter()
                                .map(|stem| format!("`{stem}.{channel}`"))
                                .collect::<Vec<_>>()
                                .join(" or ")
                        )),
                    );
                    continue;
                }
            };
            if bound
                .iter()
                .any(|(c, name)| c == contract && name == channel)
            {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_DUPLICATE_TRANSPORT_BINDING} channel '{written}' is bound twice in \
                             transports of profile '{}'",
                            profile.name.text
                        ),
                        Some(entry.channel.span),
                    )
                    .with_help("keep one binding per channel"),
                );
                continue;
            }
            bound.push((contract.to_string(), channel.to_string()));
            let transport = entry.transport.full_name();
            let offered = target_transports(target);
            if !offered.contains(&transport.as_str()) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_UNKNOWN_TRANSPORT} unknown transport '{transport}' for target '{}'",
                            target.keyword()
                        ),
                        Some(entry.transport.span),
                    )
                    .with_help(format!(
                        "target '{}' offers: {}",
                        target.keyword(),
                        offered.join(", ")
                    ))
                    .with_suggestion(&transport, offered),
                );
                continue;
            }
            profile_out.transports.push(DeployTransport {
                channel: channel.to_string(),
                contract: contract.to_string(),
                transport,
            });
        }
        if profile.transports.is_empty() {
            continue;
        }
        for (contract, _, event_model) in &contracts {
            for channel in &event_model.channels {
                if !bound
                    .iter()
                    .any(|(c, name)| c == contract && *name == channel.name)
                {
                    local.push(
                        Diagnostic::warning(
                            format!(
                                "{E_UNBOUND_TRANSPORT_CHANNEL} channel '{}' has no transport in \
                                 profile '{}'",
                                channel.name, profile.name.text
                            ),
                            Some(profile.name.span),
                        )
                        .with_help(format!(
                            "add `{} -> <transport>` to the profile's `transports` block",
                            channel.name
                        )),
                    );
                }
            }
        }
    }
}

/// Stage 4 — deployments: unique names, known application and profile,
/// then the per-deployment rules — effective settings (component
/// baselines ⊕ profile defaults ⊕ overrides), capabilities, engines, and
/// policy enforcement.
/// The `(application, component)` pairs whose bound design module **owns
/// cases** (CM5, issue pherolang#429): a `design "<path>#<Module>"` binding
/// whose module carries `cases`, or a module-less `design "<path>"` binding
/// whose design carries any. Read from the already-validated bindings; an
/// unresolved binding has been reported by rule 6 and hosts nothing.
fn cased_components(
    deploy_path: &str,
    model: &DeployModel,
    designs: &[(String, DddModel)],
) -> BTreeSet<(String, String)> {
    let mut cased = BTreeSet::new();
    for application in &model.applications {
        for component in &application.components {
            let hosts_cases = component.designs.iter().any(|binding| {
                designs
                    .iter()
                    .find(|(provided, _)| import_matches(&binding.source, deploy_path, provided))
                    .is_some_and(|(_, design)| {
                        design.modules.iter().any(|module| {
                            binding
                                .module
                                .as_deref()
                                .is_none_or(|name| name == module.name)
                                && !module.cases.is_empty()
                        })
                    })
            });
            if hosts_cases {
                cased.insert((application.name.clone(), component.name.clone()));
            }
        }
    }
    cased
}

fn stage_deployments(
    ast: &dsl::DeployFile,
    model: &mut DeployModel,
    cased: &BTreeSet<(String, String)>,
    local: &mut Vec<Diagnostic>,
) {
    // Deployments: unique names, known application and profile, then the
    // per-deployment rules — effective settings, capabilities, engines,
    // and policy enforcement.
    let mut deployment_names: Vec<(String, Span)> = Vec::new();
    // Component-name spans per application, for component-level diagnostics
    // assembled after the AST application is out of scope.
    let mut component_spans: BTreeMap<String, BTreeMap<String, Span>> = BTreeMap::new();
    for application in &ast.applications {
        let spans = component_spans
            .entry(application.name.text.clone())
            .or_default();
        for component in &application.components {
            spans.insert(component.name.text.clone(), component.name.span);
        }
    }
    for deployment in &ast.deployments {
        engine_common::register_unique_declared(
            &mut deployment_names,
            E_DUPLICATE_DEPLOY_NAME,
            &deployment.name.text,
            deployment.name.span,
            "deployment",
            local,
        );

        // The application as declared: settings and policies are typed
        // against it, whatever this deployment leaves out.
        let declared = match model
            .applications
            .iter()
            .find(|candidate| candidate.name == deployment.application.text)
        {
            Some(application) => application.clone(),
            None => {
                if !deployment.application.text.is_empty() {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "unknown application '{}' in deployment '{}'",
                                deployment.application.text, deployment.name.text
                            ),
                            Some(deployment.application.span),
                        )
                        .numbered(E_UNKNOWN_DEPLOYED_APPLICATION)
                        .with_help("deployments must reference applications of this file")
                        .with_suggestion(
                            &deployment.application.text,
                            model
                                .applications
                                .iter()
                                .map(|application| &application.name),
                        ),
                    );
                }
                continue;
            }
        };
        let without = check_without(deployment, &declared, local);
        let profile_name = match &deployment.profile {
            Some(profile) if !profile.text.is_empty() => profile.text.clone(),
            Some(_) | None => {
                // The parser reported the missing `use` line; recover with
                // no profile so the remaining rules still see the file.
                String::new()
            }
        };
        let profile = match model
            .profiles
            .iter()
            .find(|candidate| candidate.name == profile_name)
        {
            Some(profile) => Some(profile.clone()),
            None => {
                if !profile_name.is_empty() {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "unknown profile '{}' in deployment '{}'",
                                profile_name, deployment.name.text
                            ),
                            Some(
                                deployment
                                    .profile
                                    .as_ref()
                                    .map(|profile| profile.span)
                                    .unwrap_or(deployment.span),
                            ),
                        )
                        .numbered(E_UNKNOWN_DEPLOYED_PROFILE)
                        .with_help("deployments must reference profiles of this file")
                        .with_suggestion(
                            &profile_name,
                            model.profiles.iter().map(|profile| &profile.name),
                        ),
                    );
                }
                None
            }
        };

        // Rule 8 — effective settings: component baselines, then the
        // profile's defaults, then the deployment's overrides. Every
        // default/override must name a component of the application and a
        // setting from that component kind's vocabulary. Both levels are
        // validated from the AST settings (which carry spans).
        let mut effective: BTreeMap<String, BTreeMap<String, DeployValue>> = BTreeMap::new();
        for component in &declared.components {
            let mut settings = BTreeMap::new();
            for setting in &component.settings {
                settings.insert(setting.path.clone(), setting.value.clone());
            }
            effective.insert(component.name.clone(), settings);
        }
        if let Some(profile) = &profile {
            if let Some(ast_profile) = ast
                .profiles
                .iter()
                .find(|candidate| candidate.name.text == profile.name)
            {
                apply_settings(
                    &ast_profile.defaults,
                    &declared,
                    &mut effective,
                    local,
                    SettingsLevel::Default(&profile.name),
                );
            }
        }
        let mut seen_configure: Vec<String> = Vec::new();
        let mut configure_out = Vec::new();
        for setting in &deployment.configure {
            validate_setting_path_len(&setting.path, 2, local);
            let full = setting.path.full_name();
            if !engine_common::register_unique(
                &mut seen_configure,
                E_DUPLICATE_DEPLOY_NAME,
                &full,
                setting.path.span,
                format!(
                    "duplicate override '{}' in deployment '{}'",
                    full, deployment.name.text
                ),
                Some("a setting is declared once per level"),
                local,
            ) {
                continue;
            }
            if let Some((component, _)) =
                split_setting_path(&full).filter(|(component, _)| without.contains(*component))
            {
                local.push(
                    Diagnostic::error(
                        format!(
                            "override of deployment '{}' sets '{full}', but the deployment \
                             leaves out '{component}'",
                            deployment.name.text
                        ),
                        Some(setting.path.span),
                    )
                    .numbered(E_OVERRIDE_OF_LEFT_OUT_COMPONENT)
                    .with_help(format!(
                        "remove the override, or take '{component}' out of `without`"
                    )),
                );
                continue;
            }
            if let Some(value) = check_setting_against_application(
                &setting.path,
                &setting.value,
                &declared,
                local,
                &SettingsLevel::Override(&deployment.name.text),
            ) {
                if let Some((component, name)) = split_setting_path(&full) {
                    effective
                        .entry(component.to_string())
                        .or_default()
                        .insert(name.to_string(), value.clone());
                }
                configure_out.push(DeploySetting { path: full, value });
            }
        }

        // From here on the deployment is only what it runs: the components
        // left out, their settings, and their connections are gone.
        effective.retain(|component, _| !without.contains(component));
        let application = deployed_part(declared.clone(), &without);

        let Some(profile) = &profile else {
            continue; // unknown profile: the remaining rules need a target
        };

        // Rule 12 (CM5) — the case store: a component hosting cases stores
        // them in its `caseStore`, which defaults to the engine of the
        // database it `connects` to. The default lands in the effective
        // settings before capabilities and policies read them, so
        // `require (api.caseStore == "postgres")` sees it.
        let hosts_cases =
            |component: &str| cased.contains(&(application.name.clone(), component.to_string()));
        for component in &application.components {
            if !hosts_cases(&component.name) {
                continue;
            }
            if effective[&component.name].contains_key("caseStore") {
                continue;
            }
            let database_engine = application
                .connections
                .iter()
                .filter(|connection| connection.from == component.name)
                .filter_map(|connection| {
                    application
                        .components
                        .iter()
                        .find(|candidate| {
                            candidate.name == connection.to
                                && candidate.kind == ComponentKind::Database
                        })
                        .and_then(|database| {
                            effective_word(&effective[&database.name], "engine").map(str::to_string)
                        })
                })
                .next();
            if let Some(engine) = database_engine {
                effective
                    .get_mut(&component.name)
                    .expect("every component has an effective map")
                    .insert("caseStore".to_string(), DeployValue::Word(engine));
            }
        }
        // A target hosts cases natively, or — `cloudflareWorkers` — through
        // a Durable Objects or Workflows mapping of the component's kind.
        let maps = |kind: ComponentKind, resource: &str| {
            profile
                .mappings
                .iter()
                .any(|mapping| mapping.kind == kind && mapping.resource == resource)
        };
        let maps_case_hosting = |kind: ComponentKind| {
            CASE_HOSTING_MAPPINGS
                .iter()
                .any(|resource| maps(kind, resource))
        };

        // Rule 9 — capability validation: each component's intrinsic and
        // declared requirements must be covered by the target.
        for component in &application.components {
            let settings = &effective[&component.name];
            let span = component_spans
                .get(&deployment.application.text)
                .and_then(|spans| spans.get(&component.name))
                .copied()
                .unwrap_or(deployment.span);
            let mut required: Vec<&'static str> =
                kind_required_capabilities(component.kind).to_vec();
            if effective_word(settings, "engine") == Some("sqlite") {
                required.push("persistentFilesystem");
            }
            if effective_word(settings, "runtime") == Some("container") {
                required.push("container");
            }
            let case_host = hosts_cases(&component.name);
            if case_host {
                for capability in CASE_HOSTING_CAPABILITIES {
                    if !required.contains(&capability) {
                        required.push(capability);
                    }
                }
            }
            for capability in &component.requires {
                // The closed vocabulary was already validated at the
                // application, so this is only a lookup convenience.
                if let Some(capability) = PLATFORM_CAPABILITIES
                    .iter()
                    .find(|known| *known == capability)
                {
                    if !required.contains(capability) {
                        required.push(capability);
                    }
                }
            }
            for capability in required {
                let mapped = CASE_HOSTING_CAPABILITIES.contains(&capability)
                    && maps_case_hosting(component.kind);
                if !target_capabilities(profile.target).contains(&capability) && !mapped {
                    let help = if case_host && CASE_HOSTING_CAPABILITIES.contains(&capability) {
                        let kind = component.kind.keyword();
                        let mappings = CASE_HOSTING_MAPPINGS
                            .iter()
                            .map(|resource| format!("`{kind} -> {resource}`"))
                            .collect::<Vec<_>>()
                            .join(" or ");
                        format!(
                            "component '{}' binds a design module that owns cases; target '{}' \
                             hosts them only through a {mappings} mapping",
                            component.name,
                            profile.target.keyword(),
                        )
                    } else {
                        format!(
                            "target '{}' provides: {}",
                            profile.target.keyword(),
                            target_capabilities(profile.target).join(", ")
                        )
                    };
                    local.push(
                        Diagnostic::error(
                            format!(
                                "component '{}' requires capability '{}', which target '{}' \
                                 does not provide",
                                component.name,
                                capability,
                                profile.target.keyword()
                            ),
                            Some(span),
                        )
                        .numbered(E_CAPABILITY_NOT_ON_TARGET)
                        .with_help(help),
                    );
                }
            }

            // Rule 12 (CM5) — a cased component's case store must exist
            // and be hostable: a database engine the target hosts, or
            // Durable Objects through the mapping. Postgres at the edge
            // (pherolang#479) is a store only when the component connects
            // to a Hyperdrive-admitted postgres database — the Worker must
            // be able to reach it.
            if case_host {
                let target = profile.target.keyword();
                match effective_word(settings, "caseStore") {
                    None => local.push(
                        Diagnostic::error(
                            format!(
                                "component '{}' hosts cases but has no case store on target '{}'",
                                component.name, target
                            ),
                            Some(span),
                        )
                        .numbered(E_CASE_STORE_UNAVAILABLE)
                        .with_help(
                            "set `caseStore`, or connect the component to a database component \
                             whose engine it then defaults to",
                        ),
                    ),
                    Some("durableObjects") if !maps(component.kind, DURABLE_OBJECTS_MAPPING) => {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "component '{}' case store 'durableObjects' needs a `{} -> \
                                 {DURABLE_OBJECTS_MAPPING}` mapping on target '{}'",
                                    component.name,
                                    component.kind.keyword(),
                                    target
                                ),
                                Some(span),
                            )
                            .numbered(E_CASE_STORE_UNAVAILABLE)
                            .with_help("declare the mapping in the profile's `mappings` block"),
                        )
                    }
                    Some("durableObjects") => {}
                    Some(engine)
                        if !target_engines(profile.target).contains(&engine)
                            && !connects_admitted_database(
                                &application,
                                &component.name,
                                engine,
                                &effective,
                                profile,
                            ) =>
                    {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "component '{}' case store '{}' is not available on target '{}'",
                                    component.name, engine, target
                                ),
                                Some(span),
                            )
                            .numbered(E_CASE_STORE_UNAVAILABLE)
                            .with_help(engines_help(profile.target)),
                        );
                    }
                    Some(_) => {}
                }
            }

            // Rule 10 — engine/target compatibility: the issue's D1 rule —
            // a postgres database is not silently mapped onto a target
            // that cannot host it.
            if component.kind == ComponentKind::Database {
                if let Some(engine) = effective_word(settings, "engine") {
                    if !engine_admitted(profile, settings, engine) {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "database '{}' engine '{}' is not available on target '{}'",
                                    component.name,
                                    engine,
                                    profile.target.keyword()
                                ),
                                Some(span),
                            )
                            .numbered(E_ENGINE_NOT_ON_TARGET)
                            .with_help(engines_help(profile.target)),
                        );
                    }
                }
            }
        }

        // Rule 11 — policies: parsed and typed with phero-expr (the
        // `when`-condition pattern), then evaluated against the effective
        // settings. `require` conditions must hold; `prohibit` conditions
        // must not. A policy that reads a component left out is typed but
        // not evaluated.
        for policy in &profile.policies {
            check_policy(policy, &declared, &without, deployment, &effective, local);
        }

        let mut deployment_out = DeployDeployment::new(
            deployment.name.text.clone(),
            deployment.application.text.clone(),
            profile_name,
        );
        // Declaration order, each name once: `without` is the checked set.
        deployment_out.without = deployment
            .without
            .iter()
            .map(|name| name.text.clone())
            .filter(|name| without.contains(name))
            .collect();
        deployment_out.configure = configure_out;
        model.deployments.push(deployment_out);
    }
}

/// Rule 15 (pherolang#538) — the components a deployment's `without` clauses
/// leave out: each names a component of the application, once. A deployed
/// component that connects to one of them is a warning, because the
/// connection is dropped and the model has no word for an optional one; a
/// connection *from* a component left out goes silently.
fn check_without(
    deployment: &dsl::DeployDeploymentDecl,
    application: &DeployApplication,
    local: &mut Vec<Diagnostic>,
) -> BTreeSet<String> {
    let mut without = BTreeSet::new();
    let mut names: Vec<&dsl::Name> = Vec::new();
    for name in &deployment.without {
        if !application
            .components
            .iter()
            .any(|component| component.name == name.text)
        {
            local.push(
                Diagnostic::error(
                    format!(
                        "deployment '{}' leaves out unknown component '{}' — application '{}' \
                         has no such component",
                        deployment.name.text, name.text, application.name
                    ),
                    Some(name.span),
                )
                .numbered(E_UNKNOWN_DEPLOY_COMPONENT)
                .with_help("`without` must name components of the deployed application")
                .with_suggestion(
                    &name.text,
                    application
                        .components
                        .iter()
                        .map(|component| &component.name),
                ),
            );
        } else if without.insert(name.text.clone()) {
            names.push(name);
        } else {
            local.push(
                Diagnostic::error(
                    format!(
                        "deployment '{}' leaves out '{}' twice",
                        deployment.name.text, name.text
                    ),
                    Some(name.span),
                )
                .numbered(E_DUPLICATE_DEPLOY_NAME)
                .with_help("a component is left out once per deployment"),
            );
        }
    }
    for name in names {
        for connection in &application.connections {
            if connection.to != name.text || without.contains(&connection.from) {
                continue;
            }
            local.push(
                Diagnostic::warning(
                    format!(
                        "component '{}' connects to '{}', which deployment '{}' leaves out",
                        connection.from, name.text, deployment.name.text
                    ),
                    Some(name.span),
                )
                .numbered(E_CONNECTION_TO_LEFT_OUT_COMPONENT)
                .with_help(format!(
                    "the deployment drops the connection: check that '{from}' runs without \
                     '{to}', or leave out '{from}' too",
                    from = connection.from,
                    to = name.text
                )),
            );
        }
    }
    without
}

/// `application` with the components in `without`, and every connection that
/// touches one, removed.
fn deployed_part(
    mut application: DeployApplication,
    without: &BTreeSet<String>,
) -> DeployApplication {
    application
        .components
        .retain(|component| !without.contains(&component.name));
    application.connections.retain(|connection| {
        !without.contains(&connection.from) && !without.contains(&connection.to)
    });
    application
}

/// Whether a policy condition reads a component in `without`. Only the
/// shapes [`evaluate`] supports are walked; it reports the others.
fn reads_left_out(expr: &phero_expr::Expr, without: &BTreeSet<String>) -> bool {
    match &expr.kind {
        phero_expr::ExprKind::Name(name) => without.contains(name),
        phero_expr::ExprKind::FeatureAccess { receiver, .. } => reads_left_out(receiver, without),
        phero_expr::ExprKind::Binary { lhs, rhs, .. } => {
            reads_left_out(lhs, without) || reads_left_out(rhs, without)
        }
        phero_expr::ExprKind::Unary { expr, .. } => reads_left_out(expr, without),
        _ => false,
    }
}

/// Whether `component` `connects` to a database whose effective engine is
/// `engine` and which `profile` admits ([`engine_admitted`]) — the case-store
/// route for an engine the target does not host natively (pherolang#479).
fn connects_admitted_database(
    application: &DeployApplication,
    component: &str,
    engine: &str,
    effective: &BTreeMap<String, BTreeMap<String, DeployValue>>,
    profile: &DeployProfile,
) -> bool {
    application
        .connections
        .iter()
        .filter(|connection| connection.from == component)
        .filter_map(|connection| {
            application.components.iter().find(|candidate| {
                candidate.name == connection.to && candidate.kind == ComponentKind::Database
            })
        })
        .any(|database| {
            let settings = &effective[&database.name];
            effective_word(settings, "engine") == Some(engine)
                && engine_admitted(profile, settings, engine)
        })
}

/// The two-segment split of a `component.setting` path.
fn split_setting_path(path: &str) -> Option<(&str, &str)> {
    let (component, setting) = path.split_once('.')?;
    Some((component, setting))
}

/// A word-valued setting from an effective-settings map.
fn effective_word<'a>(settings: &'a BTreeMap<String, DeployValue>, name: &str) -> Option<&'a str> {
    match settings.get(name)? {
        DeployValue::Word(word) => Some(word.as_str()),
        DeployValue::Text(text) => Some(text.as_str()),
        DeployValue::Int(_) => None,
    }
}

/// The source text of a policy condition, strictly inside the parens (the
/// `when`-condition convention). `None` for the recovery placeholder.
fn policy_text(source: &str, expr: &Span) -> Option<String> {
    if expr.end >= expr.start + 2 {
        Some(source[expr.start + 1..expr.end - 1].trim().to_string())
    } else {
        None
    }
}

/// Rejects a setting path with the wrong segment count for its level
/// (component baselines are single-segment; defaults/overrides are
/// `component.setting` pairs).
fn validate_setting_path_len(
    path: &dsl::QualifiedName,
    expected: usize,
    local: &mut Vec<Diagnostic>,
) {
    if path.segments.len() != expected {
        local.push(
            Diagnostic::error(
                format!(
                    "setting path '{}' must have exactly {} segment{}",
                    path.full_name(),
                    expected,
                    if expected == 1 { "" } else { "s" }
                ),
                Some(path.span),
            )
            .numbered(E_INVALID_SETTING_PATH)
            .with_help(if expected == 1 {
                "component settings are `name: value` lines"
            } else {
                "defaults and overrides are `component.setting: value` lines"
            }),
        );
    }
}

/// Validates one baseline component setting against its kind's vocabulary
/// and lowers the value. `None` when a diagnostic was emitted.
fn check_setting_value(
    path: &dsl::QualifiedName,
    value: &dsl::DeploySettingValue,
    kind: ComponentKind,
    local: &mut Vec<Diagnostic>,
) -> Option<DeployValue> {
    let name = path.segments.last()?.text.clone();
    check_setting(&name, path.span, value, kind, local)
}

/// Validates one default/override setting against the application the
/// profile/deployment applies to: the path's first segment must name a
/// component, the second a setting from that component kind's vocabulary.
fn check_setting_against_application(
    path: &dsl::QualifiedName,
    value: &dsl::DeploySettingValue,
    application: &DeployApplication,
    local: &mut Vec<Diagnostic>,
    level: &SettingsLevel<'_>,
) -> Option<DeployValue> {
    let segments: Vec<&str> = path
        .segments
        .iter()
        .map(|segment| segment.text.as_str())
        .collect();
    let [component_name, setting_name] = segments.as_slice() else {
        return None; // the segment-count diagnostic already fired
    };
    let Some(component) = application
        .components
        .iter()
        .find(|component| component.name == *component_name)
    else {
        local.push(
            Diagnostic::error(
                format!(
                    "{} names unknown component '{}' — application '{}' has no such component",
                    level.label(),
                    component_name,
                    application.name
                ),
                Some(path.span),
            )
            .numbered(E_UNKNOWN_DEPLOY_COMPONENT)
            .with_help("defaults and overrides must name components of the deployed application")
            .with_suggestion(
                component_name,
                application
                    .components
                    .iter()
                    .map(|component| &component.name),
            ),
        );
        return None;
    };
    check_setting(setting_name, path.span, value, component.kind, local)
}

/// Which settings list a diagnostic is about (for the message's wording).
enum SettingsLevel<'a> {
    Default(&'a str),
    Override(&'a str),
}

impl SettingsLevel<'_> {
    /// The diagnostic prefix: `default of profile 'p'` /
    /// `override of deployment 'd'`.
    fn label(&self) -> String {
        match self {
            SettingsLevel::Default(name) => format!("default of profile '{name}'"),
            SettingsLevel::Override(name) => format!("override of deployment '{name}'"),
        }
    }
}

/// Validates a setting name/value pair against one kind's vocabulary.
fn check_setting(
    name: &str,
    span: Span,
    value: &dsl::DeploySettingValue,
    kind: ComponentKind,
    local: &mut Vec<Diagnostic>,
) -> Option<DeployValue> {
    let Some((_, spec)) = component_settings(kind)
        .into_iter()
        .find(|(known, _)| *known == name)
    else {
        let known = component_settings(kind)
            .into_iter()
            .map(|(known, _)| known)
            .collect::<Vec<_>>()
            .join(", ");
        local.push(
            Diagnostic::error(
                format!("unknown setting '{}' for kind '{}'", name, kind.keyword()),
                Some(span),
            )
            .numbered(E_UNKNOWN_SETTING)
            .with_help(format!("{} settings: {}", kind.keyword(), known))
            .with_suggestion(
                name,
                component_settings(kind).iter().map(|(known, _)| known),
            ),
        );
        return None;
    };
    match (&spec, value) {
        (SettingSpec::Int, dsl::DeploySettingValue::Int(value)) => Some(DeployValue::Int(*value)),
        (SettingSpec::Int, _) => {
            local.push(
                Diagnostic::error(format!("setting '{name}' expects an integer"), Some(span))
                    .numbered(E_INVALID_SETTING_VALUE)
                    .with_help("integer settings take a plain integer literal"),
            );
            None
        }
        (SettingSpec::Text, dsl::DeploySettingValue::Str(text)) => {
            Some(DeployValue::Text(text.clone()))
        }
        (SettingSpec::Text, _) => {
            local.push(
                Diagnostic::error(format!("setting '{name}' expects a string"), Some(span))
                    .numbered(E_INVALID_SETTING_VALUE)
                    .with_help("text settings take a double-quoted string"),
            );
            None
        }
        (SettingSpec::Word(allowed), dsl::DeploySettingValue::Word(word)) => {
            if allowed.contains(&word.text.as_str()) {
                Some(DeployValue::Word(word.text.clone()))
            } else {
                local.push(
                    Diagnostic::error(format!("invalid {} '{}'", name, word.text), Some(word.span))
                        .numbered(E_INVALID_SETTING_VALUE)
                        .with_help(format!("expected one of: {}", allowed.join(", "))),
                );
                None
            }
        }
        (SettingSpec::Word(_), _) => {
            local.push(
                Diagnostic::error(format!("setting '{name}' expects a word"), Some(span))
                    .numbered(E_INVALID_SETTING_VALUE)
                    .with_help("word settings take a bare name (the enum-value spelling)"),
            );
            None
        }
    }
}

/// The authored value of a profile default, before any per-deployment
/// validation (profiles are application-independent at compile time).
fn setting_value_as_authored(value: &dsl::DeploySettingValue) -> DeployValue {
    match value {
        dsl::DeploySettingValue::Int(value) => DeployValue::Int(*value),
        dsl::DeploySettingValue::Str(text) => DeployValue::Text(text.clone()),
        dsl::DeploySettingValue::Word(word) => DeployValue::Word(word.text.clone()),
    }
}

/// Applies a profile's defaults (or a deployment's overrides) onto the
/// effective-settings map, validating each AST setting against the
/// application: two-segment paths, no duplicates, and the component kind's
/// vocabulary.
fn apply_settings(
    settings: &[dsl::DeploySettingDecl],
    application: &DeployApplication,
    effective: &mut BTreeMap<String, BTreeMap<String, DeployValue>>,
    local: &mut Vec<Diagnostic>,
    level: SettingsLevel<'_>,
) {
    let mut seen: Vec<String> = Vec::new();
    for setting in settings {
        validate_setting_path_len(&setting.path, 2, local);
        let full = setting.path.full_name();
        if !engine_common::register_unique(
            &mut seen,
            E_DUPLICATE_DEPLOY_NAME,
            &full,
            setting.path.span,
            format!(
                "duplicate {} '{}' — a setting is declared once per level",
                level.label(),
                full
            ),
            None,
            local,
        ) {
            continue;
        }
        let Some(value) = check_setting_against_application(
            &setting.path,
            &setting.value,
            application,
            local,
            &level,
        ) else {
            continue;
        };
        if let Some((component_name, setting_name)) = split_setting_path(&full) {
            effective
                .entry(component_name.to_string())
                .or_default()
                .insert(setting_name.to_string(), value);
        }
    }
}

/// The artifact-side of a rule 6 binding: the noun the diagnostics spell
/// (`design`/`flow`) and the module list an imported artifact declares
/// (both the existence check and the "modules of ..." help).
trait BoundArtifact {
    /// The binding noun in diagnostics: `design` or `flow`.
    fn kind_word() -> &'static str;

    /// The module names the artifact declares, in declaration order.
    fn module_names(&self) -> Vec<&str>;
}

impl BoundArtifact for DddModel {
    fn kind_word() -> &'static str {
        "design"
    }

    fn module_names(&self) -> Vec<&str> {
        self.modules
            .iter()
            .map(|module| module.name.as_str())
            .collect()
    }
}

impl BoundArtifact for IfmlModel {
    fn kind_word() -> &'static str {
        "flow"
    }

    fn module_names(&self) -> Vec<&str> {
        self.modules
            .iter()
            .map(|module| module.name.as_str())
            .collect()
    }
}

/// Rule 6 — the shared binding core of [`check_design_binding`] and
/// [`check_flow_binding`]: the reference (as written) must resolve through
/// [`import_matches`] to one of the provided artifacts, and a `#<Module>`
/// suffix must name a module there. Only the nouns differ between the
/// twins; the resolution, module check, and wording shape are shared.
fn check_binding<B: BoundArtifact>(
    source: &str,
    module: Option<&str>,
    deploy_path: &str,
    component: &dsl::DeployComponentDecl,
    artifacts: &[(String, B)],
) -> Option<Diagnostic> {
    let resolved = artifacts
        .iter()
        .find(|(provided, _)| import_matches(source, deploy_path, provided));
    let Some((_, artifact)) = resolved else {
        return Some(
            Diagnostic::error(
                format!(
                    "component '{}' binds unknown {} \"{}\"",
                    component.name.text,
                    B::kind_word(),
                    source
                ),
                Some(component.span),
            )
            .numbered(E_UNKNOWN_COMPONENT_BINDING)
            .with_help(format!(
                "a {} binding's path must match one of this file's imports",
                B::kind_word()
            )),
        );
    };
    let module = module?;
    let modules = artifact.module_names();
    if !modules.contains(&module) {
        return Some(
            Diagnostic::error(
                format!(
                    "{} \"{}\" declares no module '{}' (component '{}')",
                    B::kind_word(),
                    source,
                    module,
                    component.name.text
                ),
                Some(component.span),
            )
            .numbered(E_UNKNOWN_COMPONENT_BINDING)
            .with_help(format!("modules of {}: {}", source, modules.join(", "))),
        );
    }
    None
}

/// Rule 6 — a design binding must reference one of the file's `.ddd`
/// imports (exact string or lexical resolution) and, when it names a
/// module, that module must exist in the imported design.
fn check_design_binding(
    binding: &phero_ir::deploy::DesignBinding,
    deploy_path: &str,
    component: &dsl::DeployComponentDecl,
    designs: &[(String, DddModel)],
) -> Option<Diagnostic> {
    check_binding(
        &binding.source,
        binding.module.as_deref(),
        deploy_path,
        component,
        designs,
    )
}

/// Rule 6 — the flow-binding twin of [`check_design_binding`].
fn check_flow_binding(
    binding: &phero_ir::deploy::FlowBinding,
    deploy_path: &str,
    component: &dsl::DeployComponentDecl,
    flows: &[(String, IfmlModel)],
) -> Option<Diagnostic> {
    check_binding(
        &binding.source,
        binding.module.as_deref(),
        deploy_path,
        component,
        flows,
    )
}

/// Rule 11 — one policy condition, end to end: parse (phero-expr), type-check
/// against the application's components (the synthetic-settings-class
/// pattern), then evaluate against the deployment's effective settings.
/// A violated `require` or satisfied `prohibit` is an error.
fn check_policy(
    policy: &DeployPolicy,
    application: &DeployApplication,
    without: &BTreeSet<String>,
    deployment: &dsl::DeployDeploymentDecl,
    effective: &BTreeMap<String, BTreeMap<String, DeployValue>>,
    local: &mut Vec<Diagnostic>,
) {
    let checker =
        phero_expr::TypeChecker::new(policy_universe(application)).with_self("", &application.name);
    let policy_help = format!(
        "in `{} ({})`",
        if policy.prohibit {
            "prohibit"
        } else {
            "require"
        },
        policy.expression
    );
    let wording = ConditionWording {
        parse_errors: ParseErrorPolicy::Emit,
        invalid_code: E_INVALID_CONDITION,
        boolean_code: E_NON_BOOLEAN_CONDITION,
        parse_prefix: "invalid policy condition: ".to_string(),
        type_errors_raw: false,
        boolean_prefix: "policy condition ".to_string(),
        lint: LintWording::Skip,
        parse_help: Some(policy_help.clone()),
        typed_help: Some(policy_help),
    };
    let outcome = check_condition(
        &policy.expression,
        ConditionSpanning::Fixed(deployment.span),
        wording,
        Some(checker),
        None,
        local,
    );
    // A policy only evaluates when it typed as boolean; every other
    // triage verdict has been diagnosed above.
    if outcome.triage != ConditionTriage::Boolean {
        return;
    }
    let ast = outcome
        .ast
        .expect("the boolean verdict implies a parsed tree");
    if reads_left_out(&ast, without) {
        return;
    }
    enforce_policy(policy, deployment, &ast, effective, local);
}

/// The synthetic policy universe of [`check_policy`]: one class per
/// component (features = the kind's setting vocabulary), plus the
/// application as a root class whose features are the components.
/// `api.replicas` is then plain feature navigation from `self` — no fake
/// `Model` assembled.
fn policy_universe(application: &DeployApplication) -> phero_expr::DomainTypes {
    let mut types = phero_expr::DomainTypes::default();
    for component in &application.components {
        let features = component_settings(component.kind)
            .into_iter()
            .map(|(name, spec)| {
                phero_ir::Feature::new(
                    name,
                    phero_ir::FeatureKind::Attribute,
                    match spec {
                        SettingSpec::Int => {
                            phero_ir::TypeRef::Primitive(phero_ir::PrimitiveType::Int)
                        }
                        SettingSpec::Text | SettingSpec::Word(_) => {
                            phero_ir::TypeRef::Primitive(phero_ir::PrimitiveType::String)
                        }
                    },
                    phero_ir::Multiplicity::REQUIRED,
                )
            })
            .collect();
        types.insert_class("", &component.name, Vec::new(), features, Vec::new());
    }
    let root_features = application
        .components
        .iter()
        .map(|component| {
            phero_ir::Feature::new(
                component.name.clone(),
                phero_ir::FeatureKind::Attribute,
                phero_ir::TypeRef::Class {
                    package: String::new(),
                    name: component.name.clone(),
                },
                phero_ir::Multiplicity::REQUIRED,
            )
        })
        .collect();
    types.insert_class("", &application.name, Vec::new(), root_features, Vec::new());
    types
}

/// Rule 11 — the require/prohibit half of [`check_policy`]: the condition
/// already parsed and typed as boolean, so evaluate it against the
/// deployment's effective settings and diagnose evaluation failures and
/// violations.
fn enforce_policy(
    policy: &DeployPolicy,
    deployment: &dsl::DeployDeploymentDecl,
    ast: &phero_expr::Expr,
    effective: &BTreeMap<String, BTreeMap<String, DeployValue>>,
    local: &mut Vec<Diagnostic>,
) {
    let value = match evaluate(ast, effective) {
        Ok(value) => value,
        Err(message) => {
            local.push(
                Diagnostic::error(
                    format!("cannot evaluate policy condition: {message}"),
                    Some(deployment.span),
                )
                .numbered(E_POLICY_NOT_EVALUATED)
                .with_help(format!(
                    "in `{} ({})`",
                    if policy.prohibit {
                        "prohibit"
                    } else {
                        "require"
                    },
                    policy.expression
                )),
            );
            return;
        }
    };
    let EvalValue::Bool(holds) = value else {
        local.push(
            Diagnostic::error(
                "policy condition did not evaluate to a boolean",
                Some(deployment.span),
            )
            .numbered(E_POLICY_NOT_EVALUATED)
            .with_help("policies are boolean conditions over the effective settings"),
        );
        return;
    };
    let violation = match (policy.prohibit, holds) {
        (false, false) => Some("require"),
        (true, true) => Some("prohibit"),
        _ => None,
    };
    if let Some(keyword) = violation {
        local.push(
            Diagnostic::error(
                format!(
                    "policy violated in deployment '{}': {} ({})",
                    deployment.name.text, keyword, policy.expression
                ),
                Some(deployment.span),
            )
            .numbered(E_POLICY_VIOLATED)
            .with_help(match keyword {
                "require" => "overrides and defaults must satisfy every `require` of the profile",
                _ => "overrides and defaults must not satisfy any `prohibit` of the profile",
            }),
        );
    }
}

/// A policy evaluation value (settings carry no floats and no options).
enum EvalValue {
    Int(i64),
    Text(String),
    Bool(bool),
}

/// The constant evaluator for policy conditions: literals, `component.setting`
/// paths, comparisons, boolean logic, and integer arithmetic with the
/// expression rules R1 (checked arithmetic) and R4 (no zero divisor). The
/// evaluated settings come from the deployment's effective settings map.
fn evaluate(
    expr: &phero_expr::Expr,
    effective: &BTreeMap<String, BTreeMap<String, DeployValue>>,
) -> Result<EvalValue, String> {
    match &expr.kind {
        phero_expr::ExprKind::Int(value) => Ok(EvalValue::Int(*value)),
        phero_expr::ExprKind::String(text) => Ok(EvalValue::Text(text.clone())),
        phero_expr::ExprKind::Bool(value) => Ok(EvalValue::Bool(*value)),
        phero_expr::ExprKind::Name(name) => Err(format!(
            "component '{name}' is used bare — reference its settings as '{name}.<setting>'"
        )),
        phero_expr::ExprKind::FeatureAccess {
            receiver,
            name,
            optional_safe: false,
        } => {
            let phero_expr::ExprKind::Name(component) = &receiver.kind else {
                return Err(
                    "only `component.setting` paths are supported, found a nested receiver"
                        .to_string(),
                );
            };
            let settings = effective.get(component).ok_or_else(|| {
                format!("unknown component '{component}' in application settings")
            })?;
            let value = settings.get(&name.value).ok_or_else(|| {
                format!(
                    "component '{component}' has no effective setting '{}'",
                    name.value
                )
            })?;
            Ok(match value {
                DeployValue::Int(value) => EvalValue::Int(*value),
                DeployValue::Text(text) => EvalValue::Text(text.clone()),
                DeployValue::Word(word) => EvalValue::Text(word.clone()),
            })
        }
        phero_expr::ExprKind::Binary { op, lhs, rhs } => {
            let lhs = evaluate(lhs, effective)?;
            let rhs = evaluate(rhs, effective)?;
            evaluate_binary(*op, lhs, rhs)
        }
        phero_expr::ExprKind::Unary { op, expr: inner } => {
            let inner = evaluate(inner, effective)?;
            match (*op, inner) {
                (phero_expr::UnOp::Not, EvalValue::Bool(value)) => Ok(EvalValue::Bool(!value)),
                (phero_expr::UnOp::Neg, EvalValue::Int(value)) => {
                    let negated = value.checked_neg();
                    negated
                        .map(EvalValue::Int)
                        .ok_or_else(|| "integer overflow in policy condition (rule R1)".to_string())
                }
                (op, _) => Err(format!("operator `{op}` applied to a non-matching value")),
            }
        }
        _ => Err(
            "only literals, `component.setting` paths, comparisons, boolean logic, and \
             integer arithmetic are supported in policy conditions"
                .to_string(),
        ),
    }
}

/// Evaluates one binary operation with the expression rules R1/R4.
fn evaluate_binary(
    op: phero_expr::BinOp,
    lhs: EvalValue,
    rhs: EvalValue,
) -> Result<EvalValue, String> {
    use phero_expr::BinOp;
    match op {
        BinOp::And | BinOp::Or => match (lhs, rhs) {
            (EvalValue::Bool(lhs), EvalValue::Bool(rhs)) => {
                Ok(EvalValue::Bool(if op == BinOp::And {
                    lhs && rhs
                } else {
                    lhs || rhs
                }))
            }
            _ => Err(format!("operator `{op}` expects boolean operands")),
        },
        BinOp::Eq | BinOp::Ne => {
            let equal = match (&lhs, &rhs) {
                (EvalValue::Int(lhs), EvalValue::Int(rhs)) => lhs == rhs,
                (EvalValue::Text(lhs), EvalValue::Text(rhs)) => lhs == rhs,
                (EvalValue::Bool(lhs), EvalValue::Bool(rhs)) => lhs == rhs,
                _ => return Err(format!("operator `{op}` compared mismatched value kinds")),
            };
            Ok(EvalValue::Bool(if op == BinOp::Eq {
                equal
            } else {
                !equal
            }))
        }
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => match (lhs, rhs) {
            (EvalValue::Int(lhs), EvalValue::Int(rhs)) => Ok(EvalValue::Bool(match op {
                BinOp::Lt => lhs < rhs,
                BinOp::Le => lhs <= rhs,
                BinOp::Gt => lhs > rhs,
                _ => lhs >= rhs,
            })),
            _ => Err(format!("operator `{op}` expects integer operands")),
        },
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => match (lhs, rhs) {
            (EvalValue::Int(lhs), EvalValue::Int(rhs)) => {
                let value = match op {
                    BinOp::Add => lhs.checked_add(rhs),
                    BinOp::Sub => lhs.checked_sub(rhs),
                    BinOp::Mul => lhs.checked_mul(rhs),
                    _ => {
                        if rhs == 0 {
                            return Err("division by zero (rule R4)".to_string());
                        }
                        lhs.checked_div(rhs)
                    }
                };
                value
                    .map(EvalValue::Int)
                    .ok_or_else(|| "integer overflow in policy condition (rule R1)".to_string())
            }
            _ => Err(format!("operator `{op}` expects integer operands")),
        },
    }
}
