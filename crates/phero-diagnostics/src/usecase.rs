//! The `driver.usecase` band: `E0800`–`E0849`, the phero-driver `.uc` use
//! case checks (`crates/phero-driver/src/usecases.rs`). Every check leads
//! its message with its code. Claim a new code by adding a documented
//! constant plus an `Entry` to `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const USECASE_BAND: &str = "driver.usecase";

/// Duplicate name in a use case.
pub const E_DUPLICATE_USE_CASE_NAME: &str = "E0800";
/// Unknown actor.
pub const E_UNKNOWN_USE_CASE_ACTOR: &str = "E0801";
/// Unknown message.
pub const E_UNKNOWN_USE_CASE_MESSAGE: &str = "E0802";
/// Step on a participant that cannot perform it.
pub const E_INVALID_STEP_PERFORMER: &str = "E0803";
/// Unresolved realizes clause.
pub const E_INVALID_REALIZATION: &str = "E0804";
/// Unknown step operation.
pub const E_UNKNOWN_STEP_OPERATION: &str = "E0805";
/// Message end not bound exactly once.
pub const E_MESSAGE_END_BINDING: &str = "E0806";
/// Unknown message endpoint.
pub const E_UNKNOWN_MESSAGE_ENDPOINT: &str = "E0807";
/// Unresolved succession node.
pub const E_UNKNOWN_SUCCESSION_NODE: &str = "E0808";
/// Succession cycle.
pub const E_SUCCESSION_CYCLE: &str = "E0809";
/// Unreachable succession node.
pub const E_UNREACHABLE_SUCCESSION: &str = "E0810";
/// Unknown capability.
pub const E_UNKNOWN_REQUIRED_CAPABILITY: &str = "E0811";
/// Capability no participant holds.
pub const E_CAPABILITY_NOT_HELD: &str = "E0812";
/// Use case breaks separation of duty.
pub const E_USE_CASE_NEVER_BOTH: &str = "E0813";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_DUPLICATE_USE_CASE_NAME,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Duplicate name in a use case",
        meaning: "`duplicate use case '<n>'`, `duplicate name '<n>' in use case '<u>'`, or `duplicate occurrence '<n>' …` — participants, steps, and messages share one namespace.",
        fix: "Rename one of the declarations.",
    },
    Entry {
        code: E_UNKNOWN_USE_CASE_ACTOR,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unknown actor",
        meaning: "`unknown actor '<a>' in use case '<u>'` — an untyped `actor` participant names an actor of an imported `.actor` policy.",
        fix: "Correct the name (the help suggests a close one), import the policy, or type the participant.",
    },
    Entry {
        code: E_UNKNOWN_USE_CASE_MESSAGE,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unknown message",
        meaning: "`unknown message '<m>' …` — a `<message>.source` or `<message>.target` reference names no message of the use case.",
        fix: "Correct the name (the help suggests a close one), or declare the message.",
    },
    Entry {
        code: E_INVALID_STEP_PERFORMER,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Step on a participant that cannot perform it",
        meaning: "`only the subject performs steps`, or the subject `must be class-typed to perform steps` — a step calls an operation of the subject's class.",
        fix: "Move the step to the subject, and type the subject with a class.",
    },
    Entry {
        code: E_INVALID_REALIZATION,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unresolved realizes clause",
        meaning: "`unknown design alias`, `unknown service`, `unknown operation`, or `ambiguous service '<s>'` — `realizes <alias>.<Service>.<operation>` must name one service operation.",
        fix: "Correct the name (the help suggests a close one), or import the design with that alias.",
    },
    Entry {
        code: E_UNKNOWN_STEP_OPERATION,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unknown step operation",
        meaning: "`unknown operation '<o>' on class '<C>'` (supertypes are searched too), or a supertype that does not resolve.",
        fix: "Correct the name (the help suggests a close one), or declare the operation on the class.",
    },
    Entry {
        code: E_MESSAGE_END_BINDING,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Message end not bound exactly once",
        meaning: "`unbound <side> end on message '<m>'`, or the end `is bound more than once`.",
        fix: "Bind each end once: in the message's `from`/`to`, or by one occurrence.",
    },
    Entry {
        code: E_UNKNOWN_MESSAGE_ENDPOINT,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unknown message endpoint",
        meaning: "`unknown participant '<p>' on message '<m>'`, or `unknown anchor '<p>.<a>'`.",
        fix: "Name a participant, and one of its occurrences or steps.",
    },
    Entry {
        code: E_UNKNOWN_SUCCESSION_NODE,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unresolved succession node",
        meaning: "`unknown node '<n>'`, `ambiguous occurrence '<n>'`, or `participant '<p>' has no occurrence or step '<n>'`.",
        fix: "Name a step, a message, an occurrence, `start`, or `done`; qualify an ambiguous occurrence with its participant.",
    },
    Entry {
        code: E_SUCCESSION_CYCLE,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Succession cycle",
        meaning: "`the successions contain a cycle through '<n>'` — a use case runs from `start` to `done` without repeating.",
        fix: "Remove one `first … then …` of the ring.",
    },
    Entry {
        code: E_UNREACHABLE_SUCCESSION,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unreachable succession node",
        meaning: "`'done' is not reachable from 'start'`, or `nodes unreachable from 'start': …`.",
        fix: "Connect the nodes with `first … then …`.",
    },
    Entry {
        code: E_UNKNOWN_REQUIRED_CAPABILITY,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Unknown capability",
        meaning: "`unknown capability '<c>' in use case '<u>'`.",
        fix: "Correct the name (the help suggests a close one), or import the policy that declares it.",
    },
    Entry {
        code: E_CAPABILITY_NOT_HELD,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Capability no participant holds",
        meaning: "`capability '<c>' is not held by any participating actor`, or every participant is forbidden it.",
        fix: "Add an actor that is granted the capability, or correct the grants.",
    },
    Entry {
        code: E_USE_CASE_NEVER_BOTH,
        band: USECASE_BAND,
        severity: Severity::Error,
        title: "Use case breaks separation of duty",
        meaning: "`capabilities '<x>' and '<y>' are never_both but use case '<u>' requires both`.",
        fix: "Split the use case, so different actors do the two steps.",
    },
];
