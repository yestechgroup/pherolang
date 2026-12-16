---
title: Actor policies
description: The syntax and rules of an actors block — actors, capabilities, grants, never_both, static and data-backed delegations — and their diagnostics.
type: reference
language: actor
section: reference
order: 10
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/overview.md]
related: [docs/guide/actor/concepts/actors-capabilities-and-grants.md, docs/guide/actor/concepts/separation-of-duty.md, docs/guide/actor/concepts/static-and-data-backed-delegations.md]
lastReviewed: 2026-12-16
---

# Actor policies

This page is the authority for what an `actors` block declares and the rules
the compiler enforces. The normative grammar is the `actors_block` and
`actor_file` productions in the
[parser module documentation](../../../../crates/phero-syntax/src/parser/mod.rs);
this page states the shape a reader writes and what it means.

## Syntax

A standalone `.actor` file is a list of imports followed by `actors` blocks.
The same block may appear inline in a `.mox` file, after the `package` line.

```actor,fragment
import "<domain>.mox"

actors <Block> {
    tenant <Class>

    actor <Name> extends <Parent> member of <Class>
    agent <Name> extends <Parent>

    capability <Capability> on <Class>
    capability <Capability> on <Class> { scope <Scope> }
    purpose <Purpose>
    obligation <Obligation>

    grant <Actor> {
        permit <kind> <Capability> when (<condition>) obligation <Obligation>
        forbid <kind> <Capability> when (<condition>)
        cedar { <Cedar policy text> }
    }

    delegation <Name> {
        from <Actor>
        to <Actor>
        purpose <Purpose>
        via <GrantRecord>
            grantee <feature>
            grantor <feature>
            while (<condition>)
            scope <feature>
        permit <kind> <Capability> when (<condition>) obligation <Obligation>
    }

    never_both { <Capability>, <Capability> }
}
```

Every clause after a name is optional except where noted below: `extends`,
`member of`, a capability's `{ scope … }`, an entry's session `<kind>`
(`human` or `agent`), `when`, and any number of `obligation` clauses. A
delegation's `purpose` and `via` clause are optional; inside `via`, `while`
and `scope` are optional. The items of a block may appear in any order.

## Semantics

- **Imports.** An `.actor` file's `import "<path>"` lines name `.mox` domain
  models, resolved relative to the policy's directory; they have no trailing
  semicolon and precede every block. The policy compiles against the union of
  the file's blocks and every imported model's inline blocks, so capabilities
  may name any imported class.
- **Actors and agents.** `actor` declares a human party; `agent` an autonomous
  software agent. An actor that declares no kind takes its nearest `extends`
  ancestor's kind, defaulting to human.
- **Effective permits.** An actor's effective permits are its own grants'
  permits plus those of every ancestor, plus the permits of delegations it
  receives.
- **Capabilities.** `capability C on T` names action `C` on class `T`. A
  `scope` body states what the capability authorizes over soft-deleted
  records: `CollectionVisibility` (collection reads include soft-deleted
  records), `Restore`, or `Purge`. A capability without a scope is an ordinary
  per-record action.
- **Grant entries.** `permit` allows and `forbid` denies; a request is allowed
  when some permit applies and no forbid applies. `when (…)` is a boolean
  condition over the capability's class. A `human` or `agent` session kind
  restricts the entry to that kind of session. Each `obligation` names
  follow-through the enforcing service performs. A `cedar { … }` entry is
  Cedar policy text carried as written.
- **Purposes and obligations.** `purpose` and `obligation` lines declare
  names, pooled across every block in view; entries and delegations may only
  name declared ones.
- **`never_both`.** No principal may hold, or exercise on one record, more
  than one capability of the group. Generated policies deny the second action
  using the history the host supplies as `context.performed`.
- **Static delegations.** A delegation without `via` names an agent and
  permits only capabilities that agent already holds; it records the
  arrangement, its purpose, and per-entry obligations.
- **Data-backed delegations.** A delegation with `via` permits its entries for
  principal `p` on record `r` exactly when some grant record `g` has `grantee`
  equal to the instance `p` acts for, `grantor` equal to `r`'s tenant, `while`
  true over `g`, and the capability's name in `g`'s `scope`. Inside `while`,
  `today` is the current date the host supplies. The delegation confers the
  `from` actor's authority, so its `to` actor may hold nothing of its own.
- **Contextual words.** `member`, `of`, `tenant`, `via`, `grantee`,
  `grantor`, `while`, `scope`, and `human` are ordinary names elsewhere. The
  other actor words — including `actor`, `agent`, `capability`, `grant`,
  `permit`, `forbid`, `when`, `obligation`, `purpose`, `delegation`, and
  `never_both` — are keywords; write `^agent` to use one as a name.

## Constraints

- An actor, capability, purpose, or obligation name is declared once per
  block; a duplicate is an error.
- Every `extends`, grant, `from`, `to`, and entry reference must name a
  declared actor or capability; an unknown name is an error, and an `extends`
  cycle is an error.
- A capability's class, and the classes named by `tenant`, `member of`, and
  `via`, must be domain classes (`E0754`).
- A `when` condition must type as boolean against the capability's class.
- A capability `scope` is one of `CollectionVisibility`, `Restore`, or
  `Purge` (`E0750`). A `CollectionVisibility` capability is decided before any
  record loads, so an entry for it cannot carry `when` (`E0752`). When the
  policy is checked with the application's designs, a scoped capability's
  class must soft-delete (`E0751`).
- Entries may only name declared obligations, and a delegation only a
  declared purpose.
- A `never_both` group names at least two capabilities, and no actor's
  effective permits may include two of them.
- A delegation states `from`, then `to`, then the optional `purpose`, then
  the optional `via`, then its entries; a `cedar` entry is not allowed in a
  delegation.
- A static delegation's `to` must be an agent, and every capability it
  permits must already be an effective permit of that agent.
- A data-backed delegation's permits must be effective permits of its `from`
  actor, and it carries only `permit` entries (`E0760`).
- A block declares at most one `tenant` (`E0753`), and a block with a
  data-backed delegation must declare one (`E0756`).
- A data-backed delegation's `to` actor, or an ancestor, must declare
  `member of` (`E0755`).
- `grantee` must be a single-valued reference from the grant record to the
  delegate's `member of` class, and `grantor` one to the tenant (`E0757`).
- `scope` must be a stored, many-valued `String` or enum attribute (`E0758`);
  an enum scope needs a literal named after each delegated capability
  (`E0759`).
- Each delegated capability's class has exactly one single-valued reference
  to the tenant (`E0761`).
- A grant record cannot declare a feature named `today` (`E0762`).

## Examples

A policy with inheritance, guards, obligations, and separation of duty:

```actor,fixture=examples/support
import "support.mox"

actors Support {
    actor Customer
    actor Agent extends Customer
    actor Finance

    capability ReadTicket on Ticket
    capability RaiseRefund on Ticket
    capability ApproveRefund on Ticket
    obligation audit

    grant Customer {
        permit ReadTicket when (!internal)
    }

    grant Agent {
        permit ReadTicket
        permit RaiseRefund when (refundCents > 0 && refundCents <= 5000) obligation audit
    }

    grant Finance {
        permit ApproveRefund when (refundCents <= 100000)
    }

    never_both { RaiseRefund, ApproveRefund }
}
```

An unknown capability scope fails with `E0750`:

```actor,fixture=examples/support,invalid=E0750
import "support.mox"

actors Archive {
    actor Clerk
    capability SeeClosedTickets on Ticket { scope Everything }
}
```

A collection-scoped capability cannot be guarded per record, `E0752`:

```actor,fixture=examples/support,invalid=E0752
import "support.mox"

actors Archive {
    actor Clerk
    capability SeeDeletedTickets on Ticket { scope CollectionVisibility }

    grant Clerk {
        permit SeeDeletedTickets when (!internal)
    }
}
```

A data-backed delegation to an actor with no `member of` fails with `E0755`:

```mox,invalid=E0755
package leave

class Organization {
    id String organizationId
}

class AdvisorFirm {
    id String advisorFirmId
}

class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
}

class LeaveBalance {
    id String leaveBalanceId
    refers Organization[1] organization
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor
    capability ReadLeaveBalance on LeaveBalance

    grant Owner {
        permit ReadLeaveBalance
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
        permit ReadLeaveBalance
    }
}
```

Complete data-backed delegations are in
[Back a delegation with a grant record](../how-to/back-a-delegation-with-a-grant-record.md);
the [support-desk policy](../../../../examples/support/support.actor) is a
complete file the project's tests compile.

## Diagnostics

The coded actor-policy findings carry a code from the `E0750`–`E0799` range,
written at the start of the message; `pherolang explain <code>` describes
each one.

| Code | Finding |
|---|---|
| `E0750` | A capability `scope` outside `CollectionVisibility`, `Restore`, `Purge`. |
| `E0751` | A scoped capability whose class does not soft-delete (checked with designs). |
| `E0752` | A `when` guard on a `CollectionVisibility` capability's entry. |
| `E0753` | More than one `tenant` in a block. |
| `E0754` | A `member of`, `tenant`, or `via` name that is not a class. |
| `E0755` | A data-backed delegation to an actor with no `member of`. |
| `E0756` | A data-backed delegation in a block with no `tenant`. |
| `E0757` | A `grantee` or `grantor` that is not the expected single-valued reference. |
| `E0758` | A `scope` that is not a stored many-valued `String` or enum attribute. |
| `E0759` | A delegated capability an enum `scope` has no literal for. |
| `E0760` | A `forbid` entry in a data-backed delegation. |
| `E0761` | A delegated capability's class with no single tenant reference. |
| `E0762` | A grant-record feature named `today`. |

Duplicate declarations, unknown actors and capabilities, `extends` cycles,
undeclared purposes and obligations, non-boolean conditions, `never_both`
violations, and delegations that exceed the delegate's authority are reported
without a code; each message names the block, the grant or delegation, and
the offending name.

## Compatibility

- A standalone `.actor` file compiles to its own versioned policy model; an
  inline block becomes part of its package in the compiled domain model. The
  two carry the same declarations.
- Capability scopes are metadata for the service that enforces the
  soft-deletion lifecycle; the generated Cedar policies are unchanged by them,
  and a consumer that cannot honour a scoped capability must refuse the model.
- Generated Cedar output is deterministic. An action whose entries carry no
  session kind, sit in no `never_both` group, and are reached by no
  data-backed delegation keeps an empty request context. The request context
  contract is in [the Cedar engineering reference](../../../CEDAR.md#the-request-context-contract).
- Static delegations appear in generated Cedar only as review comments;
  enforcing them belongs to the authorization gateway.
