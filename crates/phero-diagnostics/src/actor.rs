//! The `driver.actor` band: `E0750`–`E0799`, the phero-driver `.actor`
//! policy checks that joined the registry (`crates/phero-driver/src/lower/
//! actors.rs`). Every check prefixes its code onto the diagnostic message.
//! The band opened with pherolang#371, capability scopes
//! (`capability X on T { scope <Name> }`). The pre-registry actor
//! diagnostics (duplicates, unknown actors/capabilities, cycles, `never_both`)
//! keep their uncoded wording. Claim a new code by adding a documented
//! constant plus an `Entry` to `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const ACTOR_BAND: &str = "driver.actor";

/// `unknown scope '<s>' on capability '<c>'` — a capability's `scope`
/// names a word outside the closed vocabulary (`CollectionVisibility`,
/// `Restore`, `Purge`).
pub const E_UNKNOWN_CAPABILITY_SCOPE: &str = "E0750";
/// `capability '<c>' is scoped <s>, but '<T>' does not soft-delete` — a
/// scoped capability authorizes a soft-delete lifecycle action, so the
/// class's design must declare `lifecycle { deletion Soft; … }`. Checked
/// only when the compile is given designs.
pub const E_SCOPE_WITHOUT_SOFT_DELETE: &str = "E0751";
/// `capability '<c>' is collection-scoped and cannot carry a 'when'
/// guard` — a `CollectionVisibility` decision is made before any record
/// loads, so a per-record guard has nothing to read.
pub const E_COLLECTION_SCOPE_WHEN: &str = "E0752";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_UNKNOWN_CAPABILITY_SCOPE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Unknown capability scope",
        meaning: "`unknown scope '<s>' on capability '<c>'` — a capability's `scope` is a closed vocabulary: `CollectionVisibility` (widens collection reads to soft-deleted records), `Restore`, and `Purge` (pherolang#371).",
        fix: "Use one of `CollectionVisibility`, `Restore`, or `Purge`, or drop the `{ scope … }` block for an ordinary per-record capability.",
    },
    Entry {
        code: E_SCOPE_WITHOUT_SOFT_DELETE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Scoped capability on a class that does not soft-delete",
        meaning: "`capability '<c>' is scoped <s>, but '<T>' does not soft-delete` — every capability scope authorizes a soft-delete lifecycle action (seeing, restoring, or purging deleted records), so the class's `.ddd` design must declare `lifecycle { deletion Soft; … }`. The check runs only when the compile is given designs (pherolang#371).",
        fix: "Declare `lifecycle { deletion Soft; marker Timestamp(deletedAt); }` on the class's entity design, or drop the scope.",
    },
    Entry {
        code: E_COLLECTION_SCOPE_WHEN,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "`when` guard on a collection-scoped capability",
        meaning: "`capability '<c>' is collection-scoped and cannot carry a 'when' guard` — a `CollectionVisibility` capability is decided before any record loads (a session fact AND-composed with tenancy), so a per-record `when` guard has no record to evaluate (pherolang#371).",
        fix: "Remove the `when` guard, or express the per-record condition on an unscoped capability.",
    },
];
