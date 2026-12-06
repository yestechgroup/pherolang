---
title: Services and operations
description: Declare an application service, inject repositories, write operation signatures and delegations, and use the checked statement body.
type: reference
language: ddd
section: reference
order: 30
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/ddd/overview.md, docs/guide/ddd/reference/designs.md]
related: [docs/guide/ddd/how-to/write-an-operation-body.md, docs/guide/ddd/reference/state-machines.md]
lastReviewed: 2026-12-06
---

# Services and operations

A service is the module's public surface: it injects the repositories and
decision services its operations need, and declares the operations that
implement use cases.

## Syntax

```text
service <Name> {
    inject <Repository>;                  // one per line
    inject decision <qualified-name>;

    <Type> <name>(<params>) <clauses>;    // declared
    <name> => <Target>.<operation> <clauses>;   // delegated
    protected <either form>;

    <Type>? <name>(<params>) <clauses> => <Repository> {
        // statement body
    }
}
```

`<clauses>` appear in one canonical order:

```text
capability <a, b>?  invokes <decision.service, …>?  emits <entry, …>?
transition <Trigger>?  throws <Error, …>?  when (<condition>)?
```

Each `invokes` entry is a decision service with optional per-call parts, in
this order:

```text
<service> ({ <output> as <feature>, <input> <- <feature>, … })?
    (version <pin> | effective <dateFeature>)?  (refuse when (<condition>))?
```

Each `emits` entry is an event name with an optional owning transition and an
optional payload block:

```text
<Event> (on <Trigger>)? ({ <entry> = <expression>; … })?
```

## Semantics

- **`inject` binds a dependency by its declared name.** A body's repository
  receiver (`=> TicketRepository`) binds as `self`; every other injection is
  available by its name.
- **Declared operations declare their own signature.** The return type is
  required for a declared operation; the parameters and return type are typed
  against the imported domain.
- **Delegated operations declare no signature.** `save => TicketRepository.save`
  copies the callee's signature. The delegation target must be in the same
  module.
- **`throws` is the error vocabulary.** The application and module error
  declarations plus the `NotFound`/`Conflict` prelude. A body raise outside it
  is an error, never inferred.
- **`when` is a boolean guard.** With one machine-bearing design in the module,
  bare feature names and machine states bind; in a multi-machine module, names
  must resolve uniquely or carry the `EnumType.State` qualifier.
- **`transition` fires a machine edge.** Only a delegation to a repository's
  `save` may carry it, and the trigger must belong to the machine bound to that
  repository's design.
- **An `invokes` mapping renames one call's bindings.** Inputs and outputs
  bind to the operation's record features by name; `<output> as <feature>`
  writes an output to a differently named feature, and `<input> <- <feature>`
  reads an input from one. The record is the class the payload bullet below
  names.
- **`refuse when` blocks the save on a decision.** The condition reads the
  service's decided outputs, by the service's names, together with the
  record's features. When it is true the operation is refused and nothing is
  written.
- **`effective` picks the model version per record.** Among the provided
  versions of the decision model, the one whose `effective` date is the latest
  on or before the record's date feature applies. A `version` pin instead
  fixes one version at compile time; an entry takes one or the other.
- **`emits` declares the events an operation produces.** Each emitting
  operation is a producer with a fixed contract: its events are recorded in
  the same transaction as the save, published after commit, and delivered at
  least once.
- **`on <Trigger>` scopes an event to the transition that owns it.** The
  event fires only when the save takes that transition; an entry without `on`
  fires on every committed save.
- **The payload fills every entry the event declares.** A payload block binds
  entries explicitly; an entry it leaves out binds to the operation parameter of the
  same name, or else to the same-named feature of the operation's own record
  (`self`: the delegated repository's class, a body's receiver class, or the
  class a declared operation returns). Each binding's type must equal the
  entry's declared type exactly; coalesce an optional source with `?:`.
- **A body is orchestration-only.** `let`, `let … else error …`, assignment to
  a loaded local's feature path, `guard … else error …`, `if`/`else`, and
  `return`. Loops, local or compound reassignment, collection mutation,
  `try`/`catch`, cross-aggregate loads, and bare expression statements are
  refused by name.

## Constraints

- Clause order is fixed; `when` before `capability` is a syntax error.
- `throws` is complete: raising an error outside it is `E0373`; a delegation
  cannot narrow its target's thrown set (`E0377`).
- A body receiver must be an injected repository designed in the same module
  (`E0359`); every other statement must be in the subset (`E0360`).
- A declared repository operation takes `throws? when?` only — it cannot carry
  capabilities, invocations, emissions, or a transition binding.
- `on` must name the trigger the operation's own `transition` binds
  (`E0409`, `E0410`).
- A payload entry is bound once (`E0412`), must exist on the event (`E0411`),
  must have a source (`E0413`), and must have the declared type (`E0414`).
  Entry matching needs the event contract; without it, the written bindings
  are still type-checked.
- An event appears once per `emits` clause (`E0416`).
- A mapping must name an input or output the service declares, once
  (`E0256`), and a feature of the record class (`E0257`).
- A refusal must be a boolean condition over the outputs and the record
  (`E0258`).
- An `effective` selector must be a `date` feature of the record class
  (`E0259`), and every provided version of the model must declare a distinct
  ISO `effective` date (`E0260`, `E0261`).
- `protected` keeps an operation off the public surface; it is a leading
  modifier only. A protected operation that emits warns (`E0415`): no
  exposed path reaches its events.
- A capability granted on a **non-root** aggregate member warns; capabilities
  on roots, values, and undesignated classes stay silent.

## Examples

```ddd,fixture=examples/support/support.mox
import "support.mox";

application SupportDesk {
    base nz.example.support
    error TicketAlreadyResolved(String ticketNo);

    module desk {
        service TicketService {
            inject TicketRepository;
            boolean resolveTicket(String ticketNo) throws NotFound, TicketAlreadyResolved => TicketRepository {
                let ticket = self.findById(ticketNo) else error NotFound("Ticket", ticketNo);
                guard ticket.state != TicketState.Resolved else error TicketAlreadyResolved(ticketNo);
                ticket.state = TicketState.Resolved;
                let saved = self.save(ticket);
                return true;
            }
            resolve => TicketRepository.save emits TicketResolved on Resolve transition Resolve;
        }

        entity Ticket repository TicketRepository {
            findById;
            findAll;
            save;
            delete;
        }
        machine state: TicketState {
            initial Open;
            Open -> InProgress via Claim;
            InProgress -> Resolved via Resolve;
            terminal Resolved;
        }
    }
}
```

`resolveTicket` loads, guards, changes, saves, and returns. `resolve` delegates
to the repository's `save` and binds the machine's `Resolve` edge, so the
delegation and the lifecycle cannot drift apart. Its `TicketResolved` event
fires only on that edge, and its `ticketNo` and `state` entries bind to the
saved ticket's features of the same names.

## Diagnostics

| Code | Meaning |
|---|---|
| `E0256`, `E0257` | An `invokes` mapping names an unknown service input or output, maps one twice, or targets an unknown feature. |
| `E0258` | A `refuse when` condition does not parse or is not boolean over the outputs and the record. |
| `E0259` | An `effective` selector is not a `date` feature of the record class. |
| `E0260`, `E0261` | A model version selected by date has no ISO `effective` date, or shares one with another version. |
| `E0350` | A `transition` names no trigger of the bound machine. |
| `E0351` | A transition binding on a declared operation, or on a delegation that is not a repository `save`. |
| `E0352` | A multi-machine module requires the qualifier on a transition binding. |
| `E0353`, `E0354` | A condition path is unknown, or a name is ambiguous across the module's machines. |
| `E0355`–`E0358` | A `children` block names an unknown feature, needs a collection, names an unknown action, or targets a non-root class. |
| `E0359` | A body names a receiver the service does not inject. |
| `E0360` | A statement outside the orchestration subset, or a body that does not type. |
| `E0373` | A raised or thrown error is not in the visible vocabulary. |
| `E0377` | A delegation throws a narrower set than its target. |
| `E0409`, `E0410` | An `on` arm on an operation without a transition, or naming a trigger the operation does not fire. |
| `E0411`–`E0414` | A payload binding names an unknown entry, binds one twice, leaves one without a source, or has the wrong type. |
| `E0415` | (warning) A protected operation emits events. |
| `E0416` | The same event appears twice in one `emits` clause. |

## Compatibility

- A delegation's target is resolved in the design model; consumers never
  re-resolve a name.
- A body compiles into a checked statement list; the artifact carries the
  error vocabulary and the transition binding alongside it.
- Every emitting operation carries the producer contract in the artifact:
  each event's owning transition, the complete payload bindings, and the
  fixed transactional-outbox, at-least-once delivery semantics.
- Capabilities are validated against actor policies when the host provides
  them; a design compiled without policies is not silently treated as
  authorized.
- A decision service named by `invokes` or injected with `inject decision` is
  declared in a `.dmn` model; see [Connect decisions to the
  application](../../dmn/how-to/connect-decisions-to-the-application.md).
