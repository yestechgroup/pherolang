---
title: Actor policies (.actor)
description: Declare who may do what to which records — actors, agents, capabilities, grants, separation of duty, and delegations — and check it against the domain.
type: overview
language: actor
section: start
order: 10
status: stable
docStatus: complete
audience: [application developer]
related: [docs/guide/actor/concepts/actors-capabilities-and-grants.md, docs/guide/actor/reference/actor-policies.md, docs/guide/actor/how-to/grant-a-capability-with-a-guard.md]
lastReviewed: 2026-12-16
---

# Actor policies (.actor)

An actor policy states who may do what to which records. It names the people
and automated agents that use an application, the capabilities they can
exercise on the domain's classes, and the conditions under which each
capability holds. Phero Lang checks the policy against the domain model and
generates Cedar authorization policies from it.

## What is it?

An actor policy is one or more `actors` blocks. A block declares:

- **actors** — the human parties of the application, such as a support agent
  or a finance officer — and **agents**, autonomous software agents that act
  alongside them;
- **capabilities** — named actions on a domain class, such as
  `ResolveTicket on Ticket`;
- **grants** — which capabilities an actor holds, each optionally guarded by a
  `when` condition over the record;
- **separation-of-duty groups** (`never_both`) — capabilities no one principal
  may exercise on the same record;
- **delegations** — named transfers of authority from one actor to another,
  either static or backed by a grant record in the domain.

A block can live in two places. A standalone `.actor` file imports one or more
domain models and holds its blocks on its own. An inline `actors` block sits in
a `.mox` file beside the classes it guards. The grammar is identical and the
two forms mean the same thing; a standalone file keeps the policy reviewable
apart from the domain, and an inline block keeps a small model in one file.

## What problems does it solve?

Authorization rules usually live in application code: an `if` in a handler,
a role check in middleware, a filter in a query. Nobody can read the whole
rule set in one place, and nobody can tell whether a condition such as "only
refunds under 50 dollars" names an attribute the record really has.

An actor policy puts the rules in one file and checks them. Every capability
names a real domain class, every `when` condition is type-checked against that
class, every delegation is checked against the authority it hands out, and
every separation-of-duty group is checked over grants and delegations
together. A misspelled attribute is a compile error, not a request that is
quietly allowed.

## Key capabilities

- **Actors and agents.** Declare human actors and autonomous agents; `extends`
  shares authority down a hierarchy.
- **Guarded grants.** `permit` and `forbid` entries, each with an optional
  `when` condition typed against the capability's class.
- **Session kinds.** Restrict an entry to human sessions or to agent sessions.
- **Obligations and purposes.** Name the follow-through an entry requires and
  the purpose a delegation serves.
- **Separation of duty.** `never_both` groups capabilities that one principal
  may not both exercise.
- **Static delegations.** Record which agent may act on an actor's behalf,
  checked so an agent never gains authority it does not already hold.
- **Data-backed delegations.** Bind delegated authority to a grant record in
  the domain, so it holds only while that record says so.
- **Cedar generation.** `pherolang gen cedar` writes Cedar policies and a Cedar
  schema from the checked policy.

## A simple example

A support desk where agents resolve ordinary tickets and managers resolve the
rest:

```actor,fixture=examples/support
import "support.mox"

actors Desk {
    actor Agent
    actor Manager extends Agent

    capability ResolveTicket on Ticket

    grant Agent {
        permit ResolveTicket when (!internal)
    }

    grant Manager {
        permit ResolveTicket
    }
}
```

`Ticket` and its `internal` attribute come from the imported domain model. An
agent may resolve a ticket only when it is not internal; a manager inherits
the agent's grant through `extends` and adds an unguarded one, so a manager
may resolve any ticket.

## How it fits into Phero Lang

- `.mox` supplies the classes every capability names, and may carry inline
  `actors` blocks itself. See [Domain models](../mox/overview.md).
- `.ddd` service operations name the capability they require with a
  `capability` clause; a project check reports a granted capability that no
  operation carries. See
  [Application designs](../ddd/overview.md).
- `.ifml` views and actions name capabilities and actors with `requires:` and
  `roles:`, checked against the policy. See
  [Interaction flows](../ifml/overview.md).
- `.cmmn` cases, human tasks, and discretionary items name the capability they
  require. See [Case models](../cmmn/overview.md).

## Getting started

- [Grant a capability with a guard](how-to/grant-a-capability-with-a-guard.md)
  writes a first policy step by step.
- [Delegate to an agent](how-to/delegate-to-an-agent.md) lets an agent act on
  an actor's behalf.
- [Back a delegation with a grant record](how-to/back-a-delegation-with-a-grant-record.md)
  ties delegated authority to a record the resource's owner controls.
- [Generate and validate Cedar policies](how-to/generate-and-validate-cedar-policies.md)
  turns the policy into something an authorization service enforces.
- The [support-desk policy](../../../examples/support/support.actor) is a
  complete file the project's tests compile on every change.

## Further reading

- [Actors, capabilities, and grants](concepts/actors-capabilities-and-grants.md)
  explains the building blocks.
- [Separation of duty](concepts/separation-of-duty.md) explains `never_both`.
- [Static and data-backed delegations](concepts/static-and-data-backed-delegations.md)
  explains the two kinds of delegation and the host's part of the contract.
- [Actor policies](reference/actor-policies.md) states the syntax, semantics,
  constraints, and diagnostics.
- [The actor engineering reference](../../LANGUAGE.md#actor-policy-files-actor)
  and [the Cedar engineering reference](../../CEDAR.md) cover the compiled
  model and the generated policies.
