//! The `driver.deploy` band: `E0700`–`E0749`, the phero-driver `.deploy`
//! transport-binding checks (`crates/phero-driver/src/deploy.rs`, the rules
//! on `phero_driver::compile_deploy_str`). The band opened with
//! pherolang#462: a profile's `transports { <channel> -> <transport> }`
//! block over the imported `.evt` contracts. The pre-registry `.deploy`
//! diagnostics keep their uncoded wording. Claim a new code by adding a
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
];
