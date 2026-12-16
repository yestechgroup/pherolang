---
title: Delegate to an agent
description: Record that an autonomous agent acts on an actor's behalf with a static delegation, a purpose, and obligations.
type: how-to
language: actor
section: how-to
order: 20
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/concepts/static-and-data-backed-delegations.md]
related: [docs/guide/actor/how-to/back-a-delegation-with-a-grant-record.md, docs/guide/actor/reference/actor-policies.md]
lastReviewed: 2026-12-16
---

# Delegate to an agent

Use this page when an autonomous agent performs part of a human actor's work
and you want that arrangement declared, named, and checked. When you are done,
the delegation compiles and appears in the agent's tool manifest.

## Problem

A triage agent updates tickets on behalf of support agents. You need to record
which actor it acts for, why, and with which follow-through, and be sure the
delegation never hands the agent authority it was not already granted.

## Prerequisites

- A policy with the delegating actor and its grants; see
  [Grant a capability with a guard](grant-a-capability-with-a-guard.md).
- [Static and data-backed delegations](../concepts/static-and-data-backed-delegations.md)
  read once.

## Solution

**1. Declare the agent.** `extends` gives the agent the delegating actor's
permits, which is what makes them available to delegate.

```actor,fragment
agent TriageBot extends Agent
```

**2. Declare the purpose and the obligation.** Both are names declared in the
block and referenced from the delegation.

```actor,fragment
purpose Triage
obligation audit
```

**3. Declare the delegation.** `from` and `to` come first, in that order, then
the optional `purpose`, then the entries. Each entry may narrow the permit
with its own `when` condition, session kind, and obligations.

```actor,fragment
delegation AutoTriage {
    from Agent
    to TriageBot
    purpose Triage
    permit UpdateTicket when (!internal) obligation audit
}
```

**4. Check the policy and read the agent's manifest.** The check refuses a
delegation whose `to` is not an agent, and one that permits a capability the
agent does not already hold. `pherolang gen tools` prints each agent's
effective permits and the delegations scoped to it as JSON.

```sh
pherolang check desk.actor
pherolang gen tools desk.actor
```

## Example

```actor,fixture=examples/support
import "support.mox"

actors Desk {
    actor Agent
    agent TriageBot extends Agent
    purpose Triage
    obligation audit

    capability UpdateTicket on Ticket
    capability ResolveTicket on Ticket

    grant Agent {
        permit UpdateTicket
        permit human ResolveTicket
    }

    delegation AutoTriage {
        from Agent
        to TriageBot
        purpose Triage
        permit UpdateTicket when (!internal) obligation audit
    }
}
```

`TriageBot` inherits both of the agent's permits, but `ResolveTicket` holds
only in human sessions, so the bot never resolves a ticket. The delegation
carries `UpdateTicket` for the `Agent` actor on non-internal tickets. The delegation grants nothing new: the gateway in front
of the agent enforces the narrower entry and the purpose at runtime.

## Related reference

- [Actor policies](../reference/actor-policies.md) — the delegation rules.
- [Back a delegation with a grant record](back-a-delegation-with-a-grant-record.md)
  — when the delegate holds nothing and authority depends on data.
