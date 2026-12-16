---
title: Static and data-backed delegations
description: How a delegation moves authority between actors, the difference between static and grant-record-backed delegations, and what the host supplies.
type: concept
language: actor
section: concepts
order: 30
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/concepts/actors-capabilities-and-grants.md]
related: [docs/guide/actor/how-to/delegate-to-an-agent.md, docs/guide/actor/how-to/back-a-delegation-with-a-grant-record.md, docs/guide/actor/reference/actor-policies.md]
lastReviewed: 2026-12-16
---

# Static and data-backed delegations

A delegation is a named transfer of authority from one actor to another.
Phero Lang has two kinds: a static delegation, which records that an agent may
act for an actor, and a data-backed delegation, which holds only while a record
in the domain says so.

## Overview

A **delegation** names a `from` actor, a `to` actor, an optional purpose, and
the permits it carries. A **static delegation** has no `via` clause: it
documents and checks an agent's authority but grants nothing the agent does
not already hold. A **data-backed delegation** has a `via` clause naming a
**grant record** — a domain class whose instances say which organization has
admitted which other organization, for which capabilities, until when. Its
permits hold for a principal on a record exactly when a matching grant record
exists.

## Why does it matter?

A static delegation answers "which kind of actor may carry this authority?".
It cannot answer "for whose records?". An accounting firm that advises many
client organizations needs to read one client's leave balances only while
that client has admitted it, and to lose that access the moment the client
revokes it. That is data, owned by the client, not a rule a developer edits.

Without a data-backed delegation, that check moves into application code: a
query joins the grant table, a handler forgets to, and an advisor reads a
former client's records. The `via` clause makes the join part of the policy,
so the generated authorization policies and any row filter derived from the
policy all apply the same condition.

## How it works

**Static delegations.**

- `to` must name an agent.
- Every capability the delegation permits must already be an effective permit
  of that agent. A static delegation cannot widen authority; it records that
  the agent exercises it on the `from` actor's behalf, with an optional
  `purpose` and per-entry obligations.
- The delegation appears in the generated Cedar policies as review evidence.
  Enforcing it at runtime, including the purpose, belongs to the authorization
  gateway in front of the agent.

**Data-backed delegations.** Four declarations work together:

- `tenant <Class>` on the block names the class whose instances own the
  block's records, such as a client organization. Each delegated capability's
  class has exactly one reference to it — the record's tenant.
- `actor <Name> member of <Class>` names the class a session of that actor
  acts for, such as the advisor's firm.
- `via <GrantRecord>` names the grant-record class. Under it, `grantee` names
  the record's reference to the delegate's `member of` class, `grantor` its
  reference to the tenant, the optional `while (…)` condition says when the
  grant is in force, and the optional `scope` names the set of capability names
  the grant admits.
- The delegation's permits must be effective permits of the `from` actor. A
  data-backed delegation **confers** that authority: its `to` actor may be any
  actor, and may hold nothing of its own. It carries only `permit` entries.

A delegated permit holds for principal `p` on record `r` when some grant
record `g` has `grantee` equal to the instance `p` acts for, `grantor` equal
to `r`'s tenant, the `while` condition true, and the capability's name in
`scope`. The `while` condition may read `today`, the current date the host
supplies.

**The host's part.** Cedar evaluates one request with the data it is given, so
the host supplies three things the policy checks:

- the principal's `member` — the id of the instance its session acts for;
- the record's tenant reference, as an attribute of the resource;
- under `context.delegations`, the grant record it found for that member and
  tenant, carrying every attribute the policy reads; and `context.today` when
  the `while` condition reads `today`.

The policy re-checks the record against the principal and the resource, so a
host that passes the wrong grant record is denied, not trusted. A request
without a grant record, or without `today` when the condition needs it, does
not receive the delegated permits.

## Example

A client organization's owner reads its leave balances; an advisor reads them
only while an active, unexpired advisor-access record admits the advisor's
firm:

```mox
package leave

class Organization {
    id String organizationId
}

class AdvisorFirm {
    id String advisorFirmId
}

enum AdvisorAccessStatus {
    Active = 0
    Revoked = 1
}

enum AdvisoryScope {
    ReadLeaveBalance = 0
}

class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
    AdvisoryScope[] scope { set }
    AdvisorAccessStatus accessStatus
    date expiresOn
}

class LeaveBalance {
    id String leaveBalanceId
    refers Organization[1] organization
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor member of AdvisorFirm
    purpose AdvisoryServices
    capability ReadLeaveBalance on LeaveBalance

    grant Owner {
        permit ReadLeaveBalance
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        purpose AdvisoryServices
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
            while (accessStatus == AdvisorAccessStatus.Active && expiresOn >= today)
            scope scope
        permit ReadLeaveBalance
    }
}
```

`Advisor` holds no grant of its own. Its only route to a leave balance is the
`AdvisorRead` delegation, and that route needs an `AdvisorAccess` record whose
`advisorFirm` is the advisor's firm and whose `clientOrganization` is the
balance's `organization`.

## Relationship to other concepts

- Delegated permits are permits: they count toward
  [separation of duty](separation-of-duty.md) and join the
  [effective permits](actors-capabilities-and-grants.md) of the delegate.
- The grant record, the tenant, and the member class are ordinary
  [classes](../../mox/reference/classes.md) in the domain model.

## Further reading

- [Delegate to an agent](../how-to/delegate-to-an-agent.md) writes a static
  delegation.
- [Back a delegation with a grant record](../how-to/back-a-delegation-with-a-grant-record.md)
  writes a data-backed one.
- [Actor policies](../reference/actor-policies.md) lists every rule and
  diagnostic.
- [The Cedar engineering reference](../../../CEDAR.md#data-backed-delegations)
  states the request context in full.
