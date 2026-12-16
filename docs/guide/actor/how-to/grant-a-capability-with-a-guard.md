---
title: Grant a capability with a guard
description: Declare an actor and a capability, then grant it with a when condition the compiler checks against the domain class.
type: how-to
language: actor
section: how-to
order: 10
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/overview.md]
related: [docs/guide/actor/concepts/actors-capabilities-and-grants.md, docs/guide/actor/reference/actor-policies.md]
lastReviewed: 2026-12-16
---

# Grant a capability with a guard

Use this page when an actor may take an action only on some records — refunds
under a limit, tickets that are not internal. When you are done, the policy
compiles, and the condition is checked against the domain class.

## Problem

You have a domain model and need to say that a support agent may raise a
refund on a ticket, but only for a positive amount of at most 50 dollars, and
that every such refund is audited. The rule should live beside the other
authorization rules and fail to compile if it names an attribute the ticket
does not have.

## Prerequisites

- A domain model (`.mox`) with the class the action touches. The
  [domain-model overview](../../mox/overview.md) covers the language.
- The `pherolang` command available in your shell.
- [Actors, capabilities, and grants](../concepts/actors-capabilities-and-grants.md)
  read once.

## Solution

**1. Create a policy file next to the domain and import it.** The import path
is relative to the policy's directory and has no trailing semicolon.

```actor,fragment
import "support.mox"
```

**2. Declare the block, the actor, and the capability.** The capability names
the action and the class it acts on.

```actor,fragment
actors Refunds {
    actor Agent
    capability RaiseRefund on Ticket
}
```

**3. Declare the obligation the grant will attach.** An obligation is the
follow-through the enforcing service performs alongside the decision.

```actor,fragment
obligation audit
```

**4. Grant the capability with a `when` condition.** The condition is a
boolean expression over the capability's class; `refundCents` is an attribute
of `Ticket`.

```actor,fragment
grant Agent {
    permit RaiseRefund when (refundCents > 0 && refundCents <= 5000) obligation audit
}
```

**5. Check the policy.** A misspelled attribute, a non-boolean condition, or
an undeclared obligation is reported with the grant it belongs to.

```sh
pherolang check refunds.actor
```

## Example

The complete policy:

```actor,fixture=examples/support
import "support.mox"

actors Refunds {
    actor Agent
    capability RaiseRefund on Ticket
    obligation audit

    grant Agent {
        permit RaiseRefund when (refundCents > 0 && refundCents <= 5000) obligation audit
    }
}
```

To restrict the grant to human sessions, write the session kind after the
effect: `permit human RaiseRefund when (…)`. To deny instead of allow, use
`forbid`; a forbid always wins over a permit.

## Related reference

- [Actor policies](../reference/actor-policies.md) — every declaration and
  rule.
- [Generate and validate Cedar policies](generate-and-validate-cedar-policies.md)
  — turn the checked policy into Cedar.
- [The Cedar engineering reference](../../../CEDAR.md#conditions) — which
  conditions Cedar can express.
