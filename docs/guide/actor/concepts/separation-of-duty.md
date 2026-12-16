---
title: Separation of duty
description: How never_both stops one principal from exercising two conflicting capabilities, and what the host records to enforce it.
type: concept
language: actor
section: concepts
order: 20
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/concepts/actors-capabilities-and-grants.md]
related: [docs/guide/actor/reference/actor-policies.md, docs/guide/actor/how-to/generate-and-validate-cedar-policies.md]
lastReviewed: 2026-12-16
---

# Separation of duty

Some actions must never be taken by the same person: the one who raises a
refund should not also approve it. A `never_both` group states that rule once,
for every principal.

## Overview

A **separation-of-duty group** is a `never_both { A, B, … }` line in an
`actors` block. It names two or more capabilities that no single principal may
both exercise on the same record. The group is checked twice: when the policy
compiles, against what each actor is granted, and when a request is
authorized, against what the principal has already done.

## Why does it matter?

Separation of duty is a common control for fraud and error: two people see
every refund, every payment run, every access change. Written as code, the
rule is easy to break by accident — a new role picks up both capabilities, or
a delegation hands one of them to someone who already holds the other.

Declaring the group lets the compiler catch the static mistake — an actor
whose effective permits include both sides — and lets the generated policies
deny the runtime case, a principal who did one action and now asks for the
other.

## How it works

- **The static check.** When the policy compiles, the compiler computes every
  actor's effective permits — its own grants, its ancestors' grants, and the
  delegations it receives — and reports any actor that holds more than one
  capability of a group.
- **The runtime check.** In the generated Cedar policies each group becomes a
  pair of `forbid` rules keyed on the request's history. The host passes the
  capabilities the principal has already exercised on the record as
  `context.performed`; a request for one side of the group is denied when the
  other side is in that history.
- **The host owns the history.** Cedar evaluates one request at a time and
  keeps no state, so separation of duty is exactly as strong as the history the
  host records and supplies.

## Example

Agents raise refunds and finance approves them; no one may do both:

```actor,fixture=examples/support
import "support.mox"

actors RefundControls {
    actor Agent
    actor Finance

    capability RaiseRefund on Ticket
    capability ApproveRefund on Ticket

    grant Agent {
        permit RaiseRefund when (refundCents <= 5000)
    }

    grant Finance {
        permit ApproveRefund
    }

    never_both { RaiseRefund, ApproveRefund }
}
```

Adding `permit ApproveRefund` to the `Agent` grant makes the policy fail to
compile, because `Agent` would then hold both sides of the group.

## Relationship to other concepts

- Effective permits come from [grants and `extends`](actors-capabilities-and-grants.md).
- [Delegations](static-and-data-backed-delegations.md) count toward the static
  check: a delegated permit is a permit.

## Further reading

- [Generate and validate Cedar policies](../how-to/generate-and-validate-cedar-policies.md)
  shows the request context a host supplies.
- [Actor policies](../reference/actor-policies.md) states the rules.
- [The Cedar engineering reference](../../../CEDAR.md#never_both) shows the
  generated rules.
