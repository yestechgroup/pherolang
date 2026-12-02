//! The `driver.evt` band: `E0650`–`E0699`, the phero-driver `.evt`
//! event-contract checks (`crates/phero-driver/src/events.rs`, the rules on
//! `phero_driver::compile_evt_str`). Every check prefixes its code onto
//! the diagnostic message (`E0650 invalid version …`). The band opened
//! with pherolang#462: event versions (E0650) and the integration-event
//! mapping `publish X as Y` (E0651–E0655). The pre-registry `.evt`
//! diagnostics — import provision, type resolution, duplicates, delivery
//! policy, filters — keep their uncoded wording. Claim a new code by
//! adding a documented constant plus an `Entry` to `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const EVT_BAND: &str = "driver.evt";

/// `invalid version '<v>' on event '<e>'` — an event's `version` is not a
/// strict `MAJOR.MINOR.PATCH`. The version is the compatibility contract
/// `pherolang artifact check --against` compares (EVC4/EVC5), so a version
/// it cannot read is refused at compile time (pherolang#462).
pub const E_INVALID_EVENT_VERSION: &str = "E0650";
/// `unknown event '<e>' in publish mapping` — a `publish X as Y` names an
/// event the file does not declare, on either side.
pub const E_UNKNOWN_MAPPING_EVENT: &str = "E0651";
/// `event '<y>' cannot be published from '<x>'` — the mapping pair is not
/// a single, acyclic anti-corruption step: an event published as itself, a
/// second mapping onto the same integration event, or a target (or source)
/// that is already the other side of a mapping.
pub const E_INVALID_MAPPING: &str = "E0652";
/// `publish '<x>' as '<y>' leaves field '<f>' unbound` (or `binds unknown
/// field '<f>'`, or `binds field '<f>' twice`) — every field of the
/// integration event is bound exactly once, from the domain event, the
/// producer contract's completeness rule.
pub const E_MAPPING_FIELD: &str = "E0653";
/// `publish '<x>' as '<y>': binding for '<f>' …` — a binding expression
/// does not type against the domain event's fields, or its type is not the
/// integration field's type.
pub const E_MAPPING_BINDING_TYPE: &str = "E0654";
/// `event '<x>' is internal (published as '<y>') and cannot be <published
/// on channel 'c' | subscribed by 's'>` — a mapped domain event never
/// leaves the boundary itself; its integration event is the published
/// shape.
pub const E_INTERNAL_EVENT_PUBLISHED: &str = "E0655";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_INVALID_EVENT_VERSION,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Invalid event version",
        meaning: "`invalid version '<v>' on event '<e>'` — an event's `version` must be a strict `MAJOR.MINOR.PATCH` (three dot-separated runs of digits). The version is the event's compatibility contract: `pherolang artifact check <new> --against <old>` compares it across artifacts (EVC4/EVC5), so a version it cannot read is refused (pherolang#462).",
        fix: "Write the version as `MAJOR.MINOR.PATCH`, e.g. `event OrderPlaced version \"1.2.0\" { … }`.",
    },
    Entry {
        code: E_UNKNOWN_MAPPING_EVENT,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Unknown event in a publish mapping",
        meaning: "`unknown event '<e>' in publish mapping` — `publish X as Y` maps a domain event onto an integration event, and both must be declared in the same `.evt` file.",
        fix: "Declare the event in this file, or correct the name.",
    },
    Entry {
        code: E_INVALID_MAPPING,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Invalid publish mapping",
        meaning: "`event '<y>' cannot be published from '<x>'` — a mapping is one anti-corruption step: the two events differ, an integration event has one source, and no event is both a mapping's source and another mapping's target.",
        fix: "Map each domain event onto its own integration event once; publish the integration event, not a chain.",
    },
    Entry {
        code: E_MAPPING_FIELD,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Incomplete publish mapping",
        meaning: "`publish '<x>' as '<y>' leaves field '<f>' unbound` (or binds an unknown field, or binds one twice) — every payload field of the integration event is bound exactly once, so the published shape is always complete.",
        fix: "Add `<field> = <expression>;` for every field of the integration event, once each.",
    },
    Entry {
        code: E_MAPPING_BINDING_TYPE,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Ill-typed publish binding",
        meaning: "`publish '<x>' as '<y>': binding for '<f>' …` — a binding is a phero-expr typed against the domain event's payload fields, and its type must be the integration field's type.",
        fix: "Rewrite the expression over the domain event's fields so it yields the field's declared type.",
    },
    Entry {
        code: E_INTERNAL_EVENT_PUBLISHED,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Internal event published",
        meaning: "`event '<x>' is internal (published as '<y>') and cannot be published on channel '<c>'` (or `subscribed by '<s>'`) — the source of a `publish … as` mapping is a domain event: it may evolve freely because only its integration event crosses the boundary.",
        fix: "Publish (or subscribe to) the integration event instead.",
    },
];
