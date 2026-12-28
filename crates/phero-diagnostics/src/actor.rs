//! The `driver.actor` band: `E0750`–`E0799`, the phero-driver `.actor`
//! policy checks that joined the registry (`crates/phero-driver/src/lower/
//! actors.rs`). Every check prefixes its code onto the diagnostic message.
//! The band opened with pherolang#371, capability scopes
//! (`capability X on T { scope <Name> }`); `E0753`–`E0762` are the
//! data-backed delegation checks (pherolang#501: `tenant`, `member of`, and
//! the delegation `via` clause). `E0763` on are the
//! block's own names and rules (duplicates, unknown names, cycles,
//! `never_both`, static delegations). Claim a new code by adding a documented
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

/// `actors block '<b>' declares more than one tenant` — a block has at
/// most one `tenant` line (pherolang#501).
pub const E_DUPLICATE_TENANT: &str = "E0753";
/// `'<T>' in '<clause>' must be a class` — `member of`, `tenant`, and a
/// delegation's `via` name domain classes (pherolang#501).
pub const E_ACTOR_CLASS_REQUIRED: &str = "E0754";
/// `delegation '<d>' is data-backed, but actor '<a>' declares no 'member
/// of'` — the grantee side needs the delegate's membership (pherolang#501).
pub const E_VIA_NO_MEMBERSHIP: &str = "E0755";
/// `delegation '<d>' is data-backed, but actors block '<b>' declares no
/// 'tenant'` — the grantor side needs the resources' tenant (pherolang#501).
pub const E_VIA_NO_TENANT: &str = "E0756";
/// `` `grantee`/`grantor` '<f>' of '<G>' must be a single-valued reference
/// to '<T>' `` (or names no feature of the grant record; pherolang#501).
pub const E_VIA_REFERENCE: &str = "E0757";
/// `` `scope` '<f>' of '<G>' must be a stored many-valued String or enum
/// attribute `` (or names no feature; pherolang#501).
pub const E_VIA_SCOPE: &str = "E0758";
/// `capability '<c>' can never hold — scope '<f>' is a set of '<E>', which
/// has no literal '<c>'` (pherolang#501).
pub const E_VIA_SCOPE_UNADMITTED: &str = "E0759";
/// `delegation '<d>' is data-backed and can only permit` — a `forbid`
/// entry in a delegation with a `via` clause (pherolang#501).
pub const E_VIA_FORBID: &str = "E0760";
/// `capability '<c>' is granted on '<C>', which has no (or more than one)
/// single-valued reference to the tenant '<T>'` (pherolang#501).
pub const E_VIA_NO_TENANT_REFERENCE: &str = "E0761";
/// `grant record '<G>' declares a feature named 'today'` — the `while`
/// condition binds `today` to the host-supplied date (pherolang#501).
pub const E_VIA_TODAY_SHADOWED: &str = "E0762";

/// Duplicate name in an actors block.
pub const E_DUPLICATE_ACTOR_NAME: &str = "E0763";
/// Unknown actor.
pub const E_UNKNOWN_ACTOR: &str = "E0764";
/// Unknown capability in a policy.
pub const E_UNKNOWN_POLICY_CAPABILITY: &str = "E0765";
/// Capability on a non-class.
pub const E_CAPABILITY_NOT_ON_CLASS: &str = "E0766";
/// Capability on a non-root member.
pub const E_CAPABILITY_ON_MEMBER: &str = "E0767";
/// Malformed never_both.
pub const E_NEVER_BOTH_ARITY: &str = "E0768";
/// Actor inheritance cycle.
pub const E_ACTOR_CYCLE: &str = "E0769";
/// Separation of duty violated.
pub const E_NEVER_BOTH_VIOLATED: &str = "E0770";
/// Forbid overrides a permit.
pub const E_FORBID_OVERRIDES_PERMIT: &str = "E0771";
/// Unknown obligation.
pub const E_UNKNOWN_OBLIGATION: &str = "E0772";
/// Unknown purpose.
pub const E_UNKNOWN_PURPOSE: &str = "E0773";
/// Delegation to a non-agent.
pub const E_DELEGATION_NOT_AGENT: &str = "E0774";
/// Delegated permit without backing.
pub const E_DELEGATION_UNBACKED: &str = "E0775";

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
    Entry {
        code: E_DUPLICATE_TENANT,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "More than one tenant in an actors block",
        meaning: "`actors block '<b>' declares more than one tenant` — the `tenant` line names the one class whose instances own the block's resources; a data-backed delegation matches its grantor against it (pherolang#501).",
        fix: "Keep a single `tenant <Class>` line per actors block.",
    },
    Entry {
        code: E_ACTOR_CLASS_REQUIRED,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Data-backed delegation name is not a class",
        meaning: "`'<T>' in '<clause>' must be a class` — `member of`, `tenant`, and a delegation's `via` each name a domain class: the delegate's organization, the resources' owner, and the grant record (pherolang#501).",
        fix: "Name a class declared in (or imported into) the model.",
    },
    Entry {
        code: E_VIA_NO_MEMBERSHIP,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Data-backed delegation to an actor without membership",
        meaning: "`delegation '<d>' is data-backed, but actor '<a>' declares no 'member of'` — the grant's grantee is matched against the instance a session of the delegate acts for, so the `to` actor (or an `extends` ancestor) must declare `member of <Class>` (pherolang#501).",
        fix: "Declare `actor <a> member of <Class>`, the class the grant record's `grantee` refers to.",
    },
    Entry {
        code: E_VIA_NO_TENANT,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Data-backed delegation in a block without a tenant",
        meaning: "`delegation '<d>' is data-backed, but actors block '<b>' declares no 'tenant'` — the grant's grantor is matched against the resource's tenant, so the block must declare `tenant <Class>` (pherolang#501).",
        fix: "Add `tenant <Class>` to the actors block, the class the grant record's `grantor` refers to.",
    },
    Entry {
        code: E_VIA_REFERENCE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Invalid grantee or grantor feature",
        meaning: "`` `grantee`/`grantor` '<f>' of '<G>' must be a single-valued reference to '<T>' `` — `grantee` must refer to the delegate's `member of` class and `grantor` to the block's `tenant`, each through one stored `refers` (or `container`) feature of the grant record; also raised when the grant record has no such feature (pherolang#501).",
        fix: "Name a single-valued `refers` feature of the grant record whose target is the expected class.",
    },
    Entry {
        code: E_VIA_SCOPE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Invalid delegation scope feature",
        meaning: "`` `scope` '<f>' of '<G>' must be a stored many-valued String or enum attribute `` — the scope is the grant record's set of admitted capability names; a delegated permit holds only while the set contains the capability's name (pherolang#501).",
        fix: "Declare the scope as a set attribute, e.g. `set String scope[0..*]` or a set of an enum whose literals are capability names.",
    },
    Entry {
        code: E_VIA_SCOPE_UNADMITTED,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Delegated capability the scope can never admit",
        meaning: "`capability '<c>' can never hold — scope '<f>' is a set of '<E>', which has no literal '<c>'` — an enum-typed scope admits only its literals, so a permit for a capability that is not one is dead (pherolang#501).",
        fix: "Add the capability's name as a literal of the scope enum, or drop the permit.",
    },
    Entry {
        code: E_VIA_FORBID,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Forbid entry in a data-backed delegation",
        meaning: "`delegation '<d>' is data-backed and can only permit` — a data-backed delegation hands out authority while a grant record exists; it never narrows it, so `forbid` entries are refused (pherolang#501).",
        fix: "Remove the `forbid` entry; express the denial as a grant-level `forbid` on the delegate actor.",
    },
    Entry {
        code: E_VIA_NO_TENANT_REFERENCE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Delegated capability's class has no tenant reference",
        meaning: "`capability '<c>' is granted on '<C>', which has no (or more than one) single-valued reference to the tenant '<T>'` — the delegation matches the grantor against the resource's tenant, read through the class's one stored reference to the tenant class (pherolang#501).",
        fix: "Give the class exactly one single-valued `refers <Tenant> <name>` feature.",
    },
    Entry {
        code: E_VIA_TODAY_SHADOWED,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Grant record shadows `today`",
        meaning: "`grant record '<G>' declares a feature named 'today'` — a `while` condition binds `today` to the host-supplied current date, so a grant-record feature of that name would be silently shadowed (pherolang#501).",
        fix: "Rename the grant record's `today` feature.",
    },
    Entry {
        code: E_DUPLICATE_ACTOR_NAME,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Duplicate name in an actors block",
        meaning: "`duplicate actor`, `capability`, `purpose`, `obligation`, or `` delegation `<n>` ``, or `` duplicate actors block `<n>` ``.",
        fix: "Rename or remove one of the declarations.",
    },
    Entry {
        code: E_UNKNOWN_ACTOR,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Unknown actor",
        meaning: "`` grant names unknown actor `<a>` ``, `` actor `<b>` extends unknown actor `<a>` ``, or a delegation whose `from` or `to` names no actor.",
        fix: "Correct the name (the help suggests a close one), or declare `actor <a>`.",
    },
    Entry {
        code: E_UNKNOWN_POLICY_CAPABILITY,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Unknown capability in a policy",
        meaning: "`` grant names unknown capability `<c>` `` (or `` delegation `<d>` names … ``) — `permit`, `forbid`, and `never_both` name capabilities of the block.",
        fix: "Correct the name (the help suggests a close one), or declare `capability <c> on <Class>`.",
    },
    Entry {
        code: E_CAPABILITY_NOT_ON_CLASS,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Capability on a non-class",
        meaning: "`` capability `<c>` must be granted on a class, but `<T>` is not a class ``.",
        fix: "Name the class whose instances the capability acts on.",
    },
    Entry {
        code: E_CAPABILITY_ON_MEMBER,
        band: ACTOR_BAND,
        severity: Severity::Warning,
        title: "Capability on a non-root member",
        meaning: "`` capability `<c>` is granted on `<T>`, a non-root aggregate member `` — an aggregate is loaded and saved through its root, so authority on a member has nothing to check against.",
        fix: "Grant the capability on the aggregate root the help names.",
    },
    Entry {
        code: E_NEVER_BOTH_ARITY,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Malformed never_both",
        meaning: "`never_both expects exactly two capabilities`.",
        fix: "List two capabilities; write one constraint per pair.",
    },
    Entry {
        code: E_ACTOR_CYCLE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Actor inheritance cycle",
        meaning: "`actor inheritance cycle: <a> -> <b> -> <a>`.",
        fix: "Remove one `extends` of the ring.",
    },
    Entry {
        code: E_NEVER_BOTH_VIOLATED,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Separation of duty violated",
        meaning: "`` actor `<a>` is granted both `<x>` and `<y>` (never_both) `` — inherited grants count.",
        fix: "Remove one of the grants, or split the actor in two.",
    },
    Entry {
        code: E_FORBID_OVERRIDES_PERMIT,
        band: ACTOR_BAND,
        severity: Severity::Warning,
        title: "Forbid overrides a permit",
        meaning: "`` actor `<a>` forbids `<c>` but inherits or declares a permit for it `` — the forbid wins, so the permit has no effect.",
        fix: "Remove the permit or the forbid.",
    },
    Entry {
        code: E_UNKNOWN_OBLIGATION,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Unknown obligation",
        meaning: "`` <entry> names unknown obligation `<o>` `` — obligations are a declared vocabulary.",
        fix: "Correct the name (the help suggests a close one), or declare `obligation <o>`.",
    },
    Entry {
        code: E_UNKNOWN_PURPOSE,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Unknown purpose",
        meaning: "A delegation's `purpose` names none the policy declares.",
        fix: "Correct the name (the help suggests a close one), or declare `purpose <p>`.",
    },
    Entry {
        code: E_DELEGATION_NOT_AGENT,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Delegation to a non-agent",
        meaning: "A static delegation's `to` actor is not an `agent` — it hands an actor's authority to an agent acting for them.",
        fix: "Delegate to an `agent`, or add a `via` clause for a data-backed delegation.",
    },
    Entry {
        code: E_DELEGATION_UNBACKED,
        band: ACTOR_BAND,
        severity: Severity::Error,
        title: "Delegated permit without backing",
        meaning: "A delegation permits a capability its holder has no permit for — delegation narrows authority and never creates it.",
        fix: "Grant the capability to the holder, or drop the delegated permit.",
    },
];
