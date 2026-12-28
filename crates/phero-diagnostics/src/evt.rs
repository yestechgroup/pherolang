//! The `driver.evt` band: `E0650`–`E0699`, the phero-driver `.evt`
//! event-contract checks (`crates/phero-driver/src/events.rs`, the rules on
//! `phero_driver::compile_evt_str`). Every check prefixes its code onto
//! the diagnostic message (`E0650 invalid version …`). The band opened
//! with pherolang#462: event versions (E0650) and the integration-event
//! mapping `publish X as Y` (E0651–E0655). `E0656` on are the
//! contract's own names and delivery policy; imports, types, and filters
//! use the shared codes of `driver.domain`. Claim a new code by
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

/// Duplicate name in an event contract.
pub const E_DUPLICATE_CONTRACT_NAME: &str = "E0656";
/// Unknown event.
pub const E_UNKNOWN_CONTRACT_EVENT: &str = "E0657";
/// Unknown pii field.
pub const E_UNKNOWN_PII_FIELD: &str = "E0658";
/// Empty CloudEvents attribute.
pub const E_EMPTY_CLOUDEVENTS_ATTRIBUTE: &str = "E0659";
/// Incomplete subscription.
pub const E_EMPTY_SUBSCRIPTION: &str = "E0660";
/// Invalid delivery policy.
pub const E_INVALID_DELIVERY: &str = "E0661";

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
    Entry {
        code: E_DUPLICATE_CONTRACT_NAME,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Duplicate name in an event contract",
        meaning: "`duplicate event`, `channel`, or `subscription '<n>'`, or `duplicate payload field '<f>' in event '<e>'`.",
        fix: "Rename or remove one of the declarations.",
    },
    Entry {
        code: E_UNKNOWN_CONTRACT_EVENT,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Unknown event",
        meaning: "`unknown event '<e>' on channel '<c>'` (or `in subscription '<s>'`).",
        fix: "Correct the name (the help suggests a close one), or declare the event in this file.",
    },
    Entry {
        code: E_UNKNOWN_PII_FIELD,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Unknown pii field",
        meaning: "`unknown payload field '<f>' in pii of event '<e>'` — `pii` marks fields of the event's own payload.",
        fix: "Name a payload field of the event.",
    },
    Entry {
        code: E_EMPTY_CLOUDEVENTS_ATTRIBUTE,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Empty CloudEvents attribute",
        meaning: "`cloudEvents type` or `source on event '<e>' must not be empty`.",
        fix: "Write a non-empty value.",
    },
    Entry {
        code: E_EMPTY_SUBSCRIPTION,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Incomplete subscription",
        meaning: "`subscription '<s>' subscribes to no events`, or `names an empty consumer`.",
        fix: "List at least one event, and name the consumer.",
    },
    Entry {
        code: E_INVALID_DELIVERY,
        band: EVT_BAND,
        severity: Severity::Error,
        title: "Invalid delivery policy",
        meaning: "`unknown delivery mode '<m>'`, `unknown dead-letter channel '<c>'`, or a delivery number that is not positive.",
        fix: "Use a delivery mode the help names, a channel of this file, and positive numbers.",
    },
];
