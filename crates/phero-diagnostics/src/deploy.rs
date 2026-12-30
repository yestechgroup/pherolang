//! The `driver.deploy` band: `E0700`–`E0749`, the phero-driver `.deploy`
//! checks (`crates/phero-driver/src/deploy.rs`, the rules
//! on `phero_driver::compile_deploy_str`). The band opened with
//! pherolang#462: a profile's `transports { <channel> -> <transport> }`
//! block over the imported `.evt` contracts. `E0704` on are the
//! names, settings, target rules, and policies. Claim a new code by adding a
//! documented constant plus an `Entry` to `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const DEPLOY_BAND: &str = "driver.deploy";

/// `unknown channel '<c>' in transports of profile '<p>'` (or `ambiguous
/// channel …`) — a transport binding names a channel no imported `.evt`
/// contract declares, or one several declare unqualified.
pub const E_UNKNOWN_TRANSPORT_CHANNEL: &str = "E0700";
/// `channel '<c>' is bound twice in transports of profile '<p>'`.
pub const E_DUPLICATE_TRANSPORT_BINDING: &str = "E0701";
/// `unknown transport '<t>' for target '<target>'` — the transport is not
/// in the target's closed transport table.
pub const E_UNKNOWN_TRANSPORT: &str = "E0702";
/// `channel '<c>' has no transport in profile '<p>'` — a profile that
/// binds transports leaves an imported channel unbound (a warning: the
/// channel is placed by name downstream).
pub const E_UNBOUND_TRANSPORT_CHANNEL: &str = "E0703";

/// Unsupported import.
pub const E_UNSUPPORTED_DEPLOY_IMPORT: &str = "E0704";
/// Duplicate name in a deployment model.
pub const E_DUPLICATE_DEPLOY_NAME: &str = "E0705";
/// Unknown component kind.
pub const E_UNKNOWN_COMPONENT_KIND: &str = "E0706";
/// Unknown platform capability.
pub const E_UNKNOWN_PLATFORM_CAPABILITY: &str = "E0707";
/// Empty env name.
pub const E_EMPTY_ENV_NAME: &str = "E0708";
/// Unknown component.
pub const E_UNKNOWN_DEPLOY_COMPONENT: &str = "E0709";
/// Missing or unknown target.
pub const E_INVALID_DEPLOY_TARGET: &str = "E0710";
/// Unknown application.
pub const E_UNKNOWN_DEPLOYED_APPLICATION: &str = "E0711";
/// Unknown profile.
pub const E_UNKNOWN_DEPLOYED_PROFILE: &str = "E0712";
/// Capability missing on the target.
pub const E_CAPABILITY_NOT_ON_TARGET: &str = "E0713";
/// No usable case store.
pub const E_CASE_STORE_UNAVAILABLE: &str = "E0714";
/// Database engine missing on the target.
pub const E_ENGINE_NOT_ON_TARGET: &str = "E0715";
/// Invalid setting path.
pub const E_INVALID_SETTING_PATH: &str = "E0716";
/// Unknown setting.
pub const E_UNKNOWN_SETTING: &str = "E0717";
/// Invalid setting value.
pub const E_INVALID_SETTING_VALUE: &str = "E0718";
/// Unknown bound design or flow.
pub const E_UNKNOWN_COMPONENT_BINDING: &str = "E0719";
/// Policy cannot be evaluated.
pub const E_POLICY_NOT_EVALUATED: &str = "E0720";
/// Policy violated.
pub const E_POLICY_VIOLATED: &str = "E0721";
/// A deployed component connects to one the deployment leaves out (a
/// warning, pherolang#538).
pub const E_CONNECTION_TO_LEFT_OUT_COMPONENT: &str = "E0722";
/// An override of a component the deployment leaves out (pherolang#538).
pub const E_OVERRIDE_OF_LEFT_OUT_COMPONENT: &str = "E0723";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_UNKNOWN_TRANSPORT_CHANNEL,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown transport channel",
        meaning: "`unknown channel '<c>' in transports of profile '<p>'` (or `ambiguous channel '<c>' …`) — a transport binding names a channel of an imported `.evt` contract; the name resolves across every imported contract, and `<contract stem>.<channel>` disambiguates (pherolang#462).",
        fix: "Import the `.evt` contract that declares the channel, correct the name, or qualify it with the contract's file stem.",
    },
    Entry {
        code: E_DUPLICATE_TRANSPORT_BINDING,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Duplicate transport binding",
        meaning: "`channel '<c>' is bound twice in transports of profile '<p>'` — a profile places each channel on exactly one transport.",
        fix: "Keep one binding per channel.",
    },
    Entry {
        code: E_UNKNOWN_TRANSPORT,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown transport",
        meaning: "`unknown transport '<t>' for target '<target>'` — the transports a target offers are a closed driver table (`standalone`: `inProcess`; `dockerCompose`/`kubernetes`: `kafka`, `nats`, `rabbitmq`; `cloudflareWorkers`: `cloudflare.queues`), never authored in a source.",
        fix: "Pick a transport the profile's target offers (the help names them).",
    },
    Entry {
        code: E_UNBOUND_TRANSPORT_CHANNEL,
        band: DEPLOY_BAND,
        severity: Severity::Warning,
        title: "Channel without a transport",
        meaning: "`channel '<c>' has no transport in profile '<p>'` — the profile binds transports but leaves a channel of an imported `.evt` contract unbound, so its placement falls back to name-matching downstream.",
        fix: "Add `<channel> -> <transport>` to the profile's `transports` block.",
    },
    Entry {
        code: E_UNSUPPORTED_DEPLOY_IMPORT,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unsupported import",
        meaning: "`unsupported import \"<path>\"` — a deployment imports `.ddd` designs, `.ifml` flows, and `.evt` contracts.",
        fix: "Remove the import.",
    },
    Entry {
        code: E_DUPLICATE_DEPLOY_NAME,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Duplicate name in a deployment model",
        meaning: "`duplicate application`, `profile`, `deployment`, `component`, `setting`, `env`, `default`, or `override '<n>'`, or a component a deployment `leaves out … twice` — a name is declared once per level.",
        fix: "Rename or remove one of the entries.",
    },
    Entry {
        code: E_UNKNOWN_COMPONENT_KIND,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown component kind",
        meaning: "`unknown component kind '<k>'` — the kinds are `api`, `worker`, `database`, `queue`, `objectStore`, and `frontend`.",
        fix: "Use one of those kinds.",
    },
    Entry {
        code: E_UNKNOWN_PLATFORM_CAPABILITY,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown platform capability",
        meaning: "`unknown capability '<c>'` — a component's `requires` names platform capabilities, not actor capabilities.",
        fix: "Use a capability the help names.",
    },
    Entry {
        code: E_EMPTY_ENV_NAME,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Empty env name",
        meaning: "`env name must not be empty`.",
        fix: "Name the variable.",
    },
    Entry {
        code: E_UNKNOWN_DEPLOY_COMPONENT,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown component",
        meaning: "`unknown component '<c>' in connection …`, a setting path that `names unknown component '<c>'`, or a deployment that `leaves out unknown component '<c>'`.",
        fix: "Correct the name (the help suggests a close one), or declare the component.",
    },
    Entry {
        code: E_INVALID_DEPLOY_TARGET,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Missing or unknown target",
        meaning: "`unknown deployment target '<t>'`, or `profile '<p>' declares no `target:` line` — the targets are `standalone`, `dockerCompose`, `kubernetes`, and `cloudflareWorkers`.",
        fix: "Give the profile one of those targets.",
    },
    Entry {
        code: E_UNKNOWN_DEPLOYED_APPLICATION,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown application",
        meaning: "`unknown application '<a>' in deployment '<d>'`.",
        fix: "Correct the name (the help suggests a close one), or declare the application in this file.",
    },
    Entry {
        code: E_UNKNOWN_DEPLOYED_PROFILE,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown profile",
        meaning: "`unknown profile '<p>' in deployment '<d>'`.",
        fix: "Correct the name (the help suggests a close one), or declare the profile in this file.",
    },
    Entry {
        code: E_CAPABILITY_NOT_ON_TARGET,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Capability missing on the target",
        meaning: "`component '<c>' requires capability '<x>', which target '<t>' does not provide`.",
        fix: "Choose a target that provides it, or drop the requirement.",
    },
    Entry {
        code: E_CASE_STORE_UNAVAILABLE,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "No usable case store",
        meaning: "A component hosts `.cmmn` cases, but its case store is missing, not offered by the target, or lacks the mapping it needs.",
        fix: "Set a case store the target offers; `durableObjects` also needs its mapping.",
    },
    Entry {
        code: E_ENGINE_NOT_ON_TARGET,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Database engine missing on the target",
        meaning: "`database '<d>' engine '<e>' is not available on target '<t>'`.",
        fix: "Choose an engine the target offers.",
    },
    Entry {
        code: E_INVALID_SETTING_PATH,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Invalid setting path",
        meaning: "`setting path '<p>' must have exactly <n> segments`.",
        fix: "Write the path in the form its level takes, such as `<component>.<setting>`.",
    },
    Entry {
        code: E_UNKNOWN_SETTING,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown setting",
        meaning: "`unknown setting '<s>' for kind '<k>'` — each component kind has its own closed set of settings.",
        fix: "Use a setting the help names.",
    },
    Entry {
        code: E_INVALID_SETTING_VALUE,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Invalid setting value",
        meaning: "`setting '<s>' expects an integer` (or `a string`, `a word`), or `invalid <s> '<v>'`.",
        fix: "Write a value of the form the message names.",
    },
    Entry {
        code: E_UNKNOWN_COMPONENT_BINDING,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Unknown bound design or flow",
        meaning: "`component '<c>' binds unknown <kind> \"<path>\"`, or `<kind> \"<path>\" declares no module '<m>'`.",
        fix: "Import the file the component binds, and name a module it declares.",
    },
    Entry {
        code: E_POLICY_NOT_EVALUATED,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Policy cannot be evaluated",
        meaning: "`cannot evaluate policy condition: …`, or it `did not evaluate to a boolean` — a policy is decided at compile time from the effective settings.",
        fix: "Use only settings that have a value in the deployment.",
    },
    Entry {
        code: E_POLICY_VIOLATED,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Policy violated",
        meaning: "`policy violated in deployment '<d>': …` — a `require` is false or a `prohibit` is true under the deployment's effective settings.",
        fix: "Change the setting the policy reads, or the policy.",
    },
    Entry {
        code: E_CONNECTION_TO_LEFT_OUT_COMPONENT,
        band: DEPLOY_BAND,
        severity: Severity::Warning,
        title: "Connection to a component left out",
        meaning: "`component '<a>' connects to '<b>', which deployment '<d>' leaves out` — the deployment drops the connection, and the model cannot say whether `<a>` runs without it.",
        fix: "Check that the component runs without the one left out, or leave both out.",
    },
    Entry {
        code: E_OVERRIDE_OF_LEFT_OUT_COMPONENT,
        band: DEPLOY_BAND,
        severity: Severity::Error,
        title: "Override of a component left out",
        meaning: "`override of deployment '<d>' sets '<c>.<setting>', but the deployment leaves out '<c>'` — one deployment both configures a component and says it does not run.",
        fix: "Remove the `configure` line, or take the component out of `without`.",
    },
];
