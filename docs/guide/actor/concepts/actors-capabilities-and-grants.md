---
title: Actors, capabilities, and grants
description: How actors and agents, extends, capabilities, and guarded grants combine into the authority each principal holds.
type: concept
language: actor
section: concepts
order: 10
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/overview.md]
related: [docs/guide/actor/how-to/grant-a-capability-with-a-guard.md, docs/guide/actor/reference/actor-policies.md]
lastReviewed: 2026-12-16
---

# Actors, capabilities, and grants

Three declarations carry most of an actor policy: the actors who act, the
capabilities they can exercise, and the grants that connect the two.

## Overview

An **actor** is a party that may hold capabilities. `actor` declares a human
party; `agent` declares an autonomous software agent. A **capability** is a
named action on one domain class — `capability ResolveTicket on Ticket`. A
**grant** lists the capabilities one actor holds, as `permit` and `forbid`
entries, each with an optional `when` condition over the record. A principal's
**effective permits** are its own grants plus the grants of every actor it
`extends`.

## Why does it matter?

Separating the three keeps each rule in one place. The capability says what
the action is and which class it touches; the grant says who holds it and
under what condition. A `.ddd` operation, an `.ifml` action, or a `.cmmn` task
then names the capability, never a role, so changing who may resolve a ticket
is a one-line grant edit rather than a search through every screen and
service.

Without the split, the same rule is restated wherever the action appears, and
the copies drift. A role check that says "manager" in one handler and
"manager or lead" in another is the usual result.

## How it works

- **Actors and agents.** Both take the same optional `extends` clause. A
  declared kind is inherited: an actor that declares no kind takes its nearest
  ancestor's kind, and the default is human.
- **`extends` confers authority.** A child holds every permit of its
  ancestors in addition to its own. `actor Manager extends Agent` gives a
  manager everything an agent may do.
- **Capabilities name a class.** The class comes from an imported domain model
  (or, for an inline block, from the model around it). A capability's name is
  the action an authorization request asks about.
- **Grants are allow and deny.** `permit` allows the capability, `forbid`
  denies it. A request is allowed when some permit applies and no forbid
  applies; anything not permitted is denied.
- **`when` conditions read the record.** A condition is a boolean expression
  over the capability's class — `permit RaiseRefund when (refundCents <= 5000)`
  reads the ticket's `refundCents`. The compiler type-checks it, so a
  misspelled attribute or a comparison of the wrong types is an error.
- **Session kinds narrow an entry.** `permit human X` applies only when the
  request comes from a human session, `forbid agent X` only from an agent
  session; an entry without a kind applies to any session.
- **Obligations attach follow-through.** `permit UpdateTicket obligation
  audit` names an action the enforcing service must perform alongside the
  decision. Obligations are declared in the block with `obligation audit`.

## Example

Agents may raise refunds up to 50 dollars and must audit each one, and resolve
tickets in human sessions; finance may approve refunds up to 1000 dollars but
never resolves tickets:

```actor,fixture=examples/support
import "support.mox"

actors Refunds {
    actor Agent
    actor Finance
    agent RefundHelper extends Agent

    capability RaiseRefund on Ticket
    capability ApproveRefund on Ticket
    capability ResolveTicket on Ticket
    obligation audit

    grant Agent {
        permit RaiseRefund when (refundCents > 0 && refundCents <= 5000) obligation audit
        permit human ResolveTicket
    }

    grant Finance {
        permit ApproveRefund when (refundCents <= 100000)
        forbid ResolveTicket
    }
}
```

`RefundHelper` extends `Agent`, so it inherits both of the agent's grants. The
`human` session kind on `ResolveTicket` means the helper can raise refunds but
never resolve a ticket in an agent session.

## Relationship to other concepts

- A capability's class is a [class](../../mox/reference/classes.md)
  in the domain model, and a `when` condition uses the shared
  [expression language](../../../EXPRESSIONS.md).
- [Separation of duty](separation-of-duty.md) constrains which permits one
  principal may combine.
- [Static and data-backed delegations](static-and-data-backed-delegations.md)
  move authority from one actor to another.

## Further reading

- [Grant a capability with a guard](../how-to/grant-a-capability-with-a-guard.md)
  walks through writing a grant.
- [Actor policies](../reference/actor-policies.md) states every rule.
