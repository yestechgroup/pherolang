---
title: Generate and validate Cedar policies
description: Generate a Cedar policy set and schema from a checked actor policy, validate the pair, and know what each request must carry.
type: how-to
language: actor
section: how-to
order: 40
status: stable
docStatus: complete
audience: [application developer, platform engineer]
prerequisites: [docs/guide/actor/how-to/grant-a-capability-with-a-guard.md]
related: [docs/guide/actor/concepts/separation-of-duty.md, docs/guide/actor/concepts/static-and-data-backed-delegations.md, docs/guide/actor/reference/actor-policies.md]
lastReviewed: 2026-12-16
---

# Generate and validate Cedar policies

Use this page when an actor policy compiles and an authorization service
should enforce it. When you are done, you have a Cedar policy set and its
schema, validated against each other, and a list of what each request must
carry.

## Problem

The policy is checked, but nothing enforces it yet. You need the Cedar
policies and the Cedar schema an authorization service loads, proof that the
two agree, and the request context your service must supply so separation of
duty, session kinds, and data-backed delegations are enforced rather than
silently skipped.

## Prerequisites

- An actor policy that passes `pherolang check`; see
  [Grant a capability with a guard](grant-a-capability-with-a-guard.md).
- The `pherolang` command, and the Cedar command-line tool if you validate the
  pair yourself.

## Solution

**1. Generate the pair.** Give the `.actor` file (its imported domain models
are read from disk) or a `.mox` file with inline blocks, and an output
directory.

```sh
pherolang gen cedar support.actor -o cedar
```

Each `actors` block becomes two files named after the block: `Support.cedar`,
the policies, and `Support.cedarschema.json`, the schema. The block name is
the Cedar namespace, so actors, classes, and actions are addressed as
`Support::Agent`, `Support::Ticket`, and `Support::Action::"ResolveTicket"`.

**2. Validate the pair.** Strict validation proves every policy matches the
schema. Phero Lang's own tests validate every generated pair this way.

```sh
cedar validate --policies cedar/Support.cedar --schema cedar/Support.cedarschema.json --schema-format json
```

**3. Supply the request context.** The schema declares a context only on the
actions that need one, so a request that omits a required value fails
validation instead of being allowed:

| Context | Present when | What the host supplies |
|---|---|---|
| `performed` | the action is in a `never_both` group | the capabilities this principal has already exercised on this record |
| `sessionKind` | an entry carries `human` or `agent` | `"human"` or `"agent"`, the kind of session the request was authenticated as |
| `delegations` | a data-backed delegation permits the action | the grant record found for the principal's `member` and the record's tenant, under the delegation's name; omitted when there is none |
| `today` | a `while` condition reads `today` | the current date |

**4. Supply the entity attributes.** Every attribute a `when` condition reads
is an attribute of the resource entity. An actor with `member of` has a
`member` attribute holding the id of the instance its session acts for, and a
record a data-backed delegation reaches carries its tenant reference.

## Example

A policy with a guard and a separation-of-duty group:

```actor,fixture=examples/support
import "support.mox"

actors Support {
    actor Agent
    actor Finance

    capability RaiseRefund on Ticket
    capability ApproveRefund on Ticket

    grant Agent {
        permit RaiseRefund when (refundCents > 0 && refundCents <= 5000)
    }

    grant Finance {
        permit ApproveRefund when (refundCents <= 100000)
    }

    never_both { RaiseRefund, ApproveRefund }
}
```

`pherolang gen cedar` writes `Support.cedar` and `Support.cedarschema.json`.
Both refund actions are in the `never_both` group, so their requests carry
`performed`. No actor is granted both, and the runtime check covers the rest:
a request to approve a refund on a ticket whose history for that principal is
`{"performed": ["RaiseRefund"]}` is denied. The guard reads
`refundCents`, so the `Ticket` entity in each request carries that attribute.

## Related reference

- [Actor policies](../reference/actor-policies.md) — the policy rules the
  pair is generated from.
- [The Cedar engineering reference](../../../CEDAR.md) — the request context
  contract, the type mapping, and the conditions Cedar can express.
- The [generated support-desk pair](../../../../tests/conformance/cedar/Support.cedar)
  — a complete example the tests validate.
