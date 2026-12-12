# Case management (.cmmn)

> **Learning the language?** Start with the [case management
> guide](guide/cmmn/overview.md): overview, two concepts, and reference,
> written for people using the language. This page is the engineering
> contract.

## Overview

A `.cmmn` file declares a **case**: the adaptive, event-and-condition-driven
work coordinated around a domain — the CMMN 1.1 (OMG formal/2016-06-01)
notion of case management, in the Phero Lang idiom. A case is *not* a
workflow and *not* a state machine: its plan declares the work that is
**available** (tasks, service tasks, milestones, grouped into stages) and
the **criteria** under which each item activates, without prescribing a
sequence. Sibling tasks are concurrent by default; ordering exists only
where a criterion imposes it.

The division of responsibility this surface codifies:

- The **domain** (`.mox`) owns the data and its invariants.
- The **domain lifecycle** (`.ddd` machines) owns an aggregate's valid state
  transitions.
- The **case** owns the work: who does what, when, and why.
- The **engine** executes — Phero Lang authors and validates, the
  [cmmn-rs](https://github.com/yestechgroup/cmmn-rs) engine runs compiled
  definitions (see the [backend](#tooling)).

A lending application is the canonical shape: `VerifyBorrower` and
`CollectFinancials` can run concurrently; `CreditAssessment` activates only
once both complete; a credit-committee milestone marks the goal. The
application's aggregate state stays in the domain; the case coordinates the
work *around* it. **The domain owns its state; the case owns its work.**

The fence below is the canonical fixture's shape
(`tests/conformance/cmmn/lending.cmmn`), its imports repointed so it
compiles from this document (the docs fences are compiled by CI):

```cmmn
import "../tests/conformance/cmmn/lending.mox"
import "../tests/conformance/cmmn/lending.evt"
import "../tests/conformance/cmmn/lending.actor"
import "../tests/conformance/cmmn/lending.ddd" as lending

case CommercialLoan {

    roles {
        role relationship_manager as RelationshipManager;
        role credit_analyst as CreditAnalyst;
    }

    case_file {
        /// The borrower under assessment.
        Borrower[0..1] borrower;
        /// Financial statements received during assessment.
        FinancialStatements[] financials;
    }

    stage Intake {
        task VerifyBorrower {
            performer: relationship_manager;
        }
        milestone ApplicationReady {
            entry on VerifyBorrower.complete;
        }
    }

    stage Assessment {
        entry on ApplicationReady.occur;
        task CreditAssessment {
            performer: credit_analyst;
            entry on ApplicationReady.occur;
            exit on AssessmentComplete.occur;
        }
        service ScoreApplication {
            execute lending.CreditAssessmentService.assess;
            inputs { statements = financials borrower }
            entry on financials.create, financials.update when (financials.size() > 0);
            required;
        }
        milestone AssessmentComplete {
            entry on CreditAssessment.complete, ScoreApplication.complete;
        }
        /// The assessment's service level: it breaches after 72 hours.
        timer AssessmentSla {
            after "PT72H";
        }
        /// A breached service level enables an escalation.
        task EscalateAssessment {
            performer: relationship_manager;
            entry on AssessmentSla.occur;
        }
    }
}
```

## Anatomy

- **`case`** — the declaration. Names are unique per file.
- **`roles`** — case roles a human task's `performer` names. A role may
  bind to an `.actor` surface actor (`role analyst as Analyst`): validated
  authorization metadata, carried on the artifact, with no CMMN semantics.
- **`case_file`** — typed case-file items, using the `.mox` attribute
  production (`Type[mult]? name;`). Multiplicity defaults to `0..1` (the
  `.mox` feature convention); `[1..1]`, `[0..*]`/`[]`, and `[1..*]` are the
  other engine-supported shapes. Plan items and case-file items share one
  namespace per case, so criterion references stay unambiguous.
- **Plan items** — `task` (human work; optional `performer: <role>`),
  `service` (an `execute <alias>.<Service>.<operation>;` binding, the
  use-case `realizes` rule; executing an operation with no statement body,
  delegation, or body receiver warns `E0635` — the design gives the task
  nothing to run, pherolang#465), `decision` (an `invokes <qualified-name>;`
  binding into a sibling `.dmn` decision model, [below](#decision-tasks)),
  `milestone` (a goal; entry criteria only), `timer` (a timer event
  listener, [below](#timers)), and `stage` (grouping; the only kind that
  nests plan items).
- **Criteria** — `entry on <part>, <part> when (...);` and `exit on ...;`.
  An on-part is `item.word` — a plan item standard event (`create`,
  `enable`, `start`, `complete`, `terminate`, `fail`, `occur`) or a
  case-file transition (`create`, `update`, `delete`, `addChild`,
  `removeChild`) — or a bare `name` naming an event of an imported `.evt`
  contract. All on-parts must occur for the criterion to satisfy; the
  optional `when (...)` if-part is a boolean phero-expr condition over the
  case file, type-checked at compile time (below). Milestones carry no
  exit criteria.
- **Flags** — `required;` (the containing stage cannot complete without
  the item), `repeats;` (repetition on completion), and `auto;`
  (auto-start — an explicit FALSE manual-activation rule; the CMMN default
  is manual activation, so entry criteria *enable* a task and a human
  starts it). `discretionary task` marks work a knowledge worker plans
  into the case at runtime; discretionary milestones are rejected.

## Artifact wire format

`pherolang ir file.cmmn` emits the standalone
[`phero_ir::cmmn::CmmnModel`](../crates/phero-ir/src/cmmn.rs) artifact — the
versioned wire format in the Phero Lang artifact family
(`CMMN_MODEL_FORMAT_VERSION`, camelCase keys, adjacent tagging, an empty
artifact serializing as exactly `{"formatVersion":2}`). The wire carries
**names as written and `when` conditions verbatim** (the wire rule 9
convention); resolution and expression semantics are driver concerns, never
wire concerns. The plan is a **flat graph**: stages reference children by
name, and a case's root items are the ones no stage lists.

## Grammar

The normative EBNF lives once in the parser module docs
([`crates/phero-syntax/src/parser/mod.rs`](../crates/phero-syntax/src/parser/mod.rs),
section "`.cmmn` case management sources"); `pherolang fmt` canonicalizes to
the layout documented on [`format_cmmn`](../crates/phero-syntax/src/fmt.rs).
Every `case` word is a contextual identifier (escapable with `^`);
`import`, `as`, `on`, and `when` are real lexer keywords. The transition
vocabularies are deliberately **not** syntax — both segments of an on-part
are plain names and the driver validates the tail against its closed
tables (the `.deploy` vocabulary discipline).

## Resolution & validation

`compile_cmmn_str` (normative contract on
[`crates/phero-driver/src/lib.rs`](../crates/phero-driver/src/lib.rs)) resolves a
`.cmmn` file against **five import buckets**: raw `.mox` domains, plus
pre-compiled `EventModel`, `ActorModel`, `DddModel`, and `DmnModel` pairs
the host provides. Imports match by exact path or lexical resolution relative
to the case file (the `.deploy` rule); only design imports take an alias,
because aliases exist for `execute`.

The numbered rules (quoted here in brief, specified in full on the entry
point): unprovided imports; case-name uniqueness; role uniqueness and
`.actor` binding resolution; case-file item typing through the domain
union (`unknown type`, `ambiguous type`); the shared plan-item/case-file
namespace; performer placement and role resolution; `execute` placement,
necessity, and design resolution; discretionary placement; criterion
resolution (milestone exit criteria, on-part sources, transition
vocabularies, event resolution); `when` typing; decision-task
placement, service resolution, and case-file binding; and the structural
binding types ([below](#decision-tasks)).

**Diagnostic codes.** Every rule's diagnostic carries a registered code of
the `driver.cmmn` band (`E0600`–`E0649`, pherolang#430) as a message prefix
— `pherolang explain E0617` resolves one, and
[DIAGNOSTICS.md](DIAGNOSTICS.md) is the generated table. A pinned decision
task's failures carry the shared pin codes `E0252`–`E0254`; the shared
import, case-file type-resolution, and raw checker type-error/lint wordings
stay uncoded, as on every surface that shares them.

**Cross-layer citizenship.** Beyond the compile, a case takes part in the
application (pherolang#430): every criterion on-part is a `triggeredBy`
graph edge (so `graph query affected-by` reaches the plan items listening to
a plan item, a case-file item, or an event — [GRAPH.md](GRAPH.md)); the
union integrity pass reads the cases bucket (`X0016` warns on a `when`
the reference lowering rejects, `X0017` on roles bound to actors the
application does not declare); and `.intent` files link case work through
the `case` / `planItem` element kinds ([INTENTS.md](INTENTS.md)).

**`when` conditions** type-check against a *synthetic case universe* (the
`.deploy` settings-universe pattern): the case file as a class whose
features are the case-file items (typed by the imported domains), each plan
item as a class of boolean transition predicates, and the case itself as
the root class. `case_file.financials.size() > 0` and
`VerifyBorrower.complete` are plain feature navigation from `self`; the
condition must be boolean, and the expression rules R1–R9 of
[docs/EXPRESSIONS.md](EXPRESSIONS.md) apply and are cited in errors. Every
**resolved** decision task extends the universe with its service's output
decisions — [below](#decision-tasks).

## Decision tasks

A **`decision` plan item** invokes a decision service declared in a
sibling `.dmn` decision model — the decision dimension
([docs/DMN.md](DMN.md)) as case work:

```cmmn
import "../tests/conformance/cmmn/decision.mox"
import "../tests/conformance/cmmn/decision.dmn"

case Underwriting {
    case_file {
        /// The application under assessment.
        Application[1..1] application;
        /// The assessment once the decision task has run.
        Assessment[0..1] assessment;
    }
    stage Assessment {
        entry on application.create;
        decision assess {
            invokes Underwriting.LoanAssessmentService;
            inputs { application }
            outputs { assessment }
            entry on application.create when (Verdict);
            required;
        }
        milestone Assessed {
            entry on assess.complete;
        }
    }
}
```

The body carries exactly one **`invokes <qualified-name>;`** clause (a
duplicate is a parse error, the `execute`-clause rule) plus optional
**`inputs { <name>... }`** and **`outputs { <name>... }`** brace
name-lists — the `.dmn` service name-list shape, whitespace-separated
names. Canonical member order is `invokes`, `inputs`, `outputs`, then the
criteria and flags; decision tasks take no `performer` (the
only-a-human-task-carries-performer rule extends, as do the stray-clause
diagnostics for `inputs`/`outputs` on a non-decision item).

- **Version pins.** The `invokes` clause may carry `version compatible`
  or `version "X.Y.Z"` — the same pin grammar and resolution rules the
  `.ddd` decision references use (pherolang#154; see the `.dmn` surface's
  Versioning section): an exact pin resolves to the same-name service at
  that version, `compatible` to the highest declared version in the
  highest major present, and an unsatisfiable pin names the service, the
  pin, and the versions available.
- **Resolution.** The qualified name resolves **by its last segment** (the
  rule-17 convention: `Underwriting.LoanAssessmentService` and the bare
  `LoanAssessmentService` are the same service) union-wide against the
  provided `.dmn` models' decision services. An empty decisions bucket
  lowers the clause **unvalidated** (the plain-`compile_ddd_str`
  records-names-unvalidated precedent); a non-empty bucket with an unknown
  service errors naming the task and the service, with a did-you-mean help
  line over the declared set. The artifact lowers the name **as authored**.
- **Case-file binding.** Every `inputs`/`outputs` name must be a declared
  **case-file item of the same case** (the execute-binding existence bar;
  a plan-item name is not enough). Unknown names error with a
  did-you-mean help over the case's case-file items.
- **Binding types (rule 13, pherolang#430).** Once the service resolves,
  the bindings agree with its declared types **structurally** — hard
  errors when they do not:
  - *inputs* — every service input is supplied by a bound input item: an
    item of the same name, or a same-named **feature** of a class-typed
    item, of a compatible type (`E0621`). Above, `application.amount`
    supplies the service's `amount: int`.
  - *outputs* — every bound output item matches one service output: a
    single-output decision of a compatible type, or a multi-output decision
    whose named components **cover every feature** of the item's class
    (`E0622`). Above, `Assessment {outcome, reason}` is covered by
    `LoanAssessment`'s components.
  - *compatible* means equal types, with any two numeric primitives
    agreeing (FEEL has one `number`). A service input whose type the model
    does not declare (a multi-output decision used as an input) is not
    judged.
- **Universe.** Every resolved service's output decisions join the
  synthetic case universe, so guards can reference them: a **single-output
  decision** inserts an entry named by the decision typed with its output
  type (`Verdict` above is a boolean guard); a **multi-output decision**
  inserts a class named by the decision whose fields are its named
  outputs (`LoanAssessment.outcome`). Unresolved tasks contribute nothing.
  The universe is assembled on the `phero_expr::DomainTypes`
  (`insert_class`) — never a fake model.

**Resolved mappings (pherolang#467).** Rule 13's agreement is also
recorded: the binding carries `inputSources` — for each supplied service
input, the case-file item and, when a feature of a class-typed item supplies
it, the feature `path` (`{"parameter": "amount", "item": "application",
"path": "amount"}`) — and `outputTargets`, one per bound output item, naming
the decision whose result lands in it (`{"parameter": "LoanAssessment",
"item": "assessment"}`). Both are sparse (absent when the service did not
resolve). The reference lowering emits them as the engine's parameter
mappings — see [service task inputs](#service-task-inputs).

## Service task inputs

A service task hands its executed operation arguments from the case file
(pherolang#467). An optional `inputs` list on the service names where each
operation parameter comes from:

```cmmn
import "../tests/conformance/cmmn/lending.mox"
import "../tests/conformance/cmmn/lending.ddd" as lending

case Scoring {
    case_file {
        FinancialStatements[] financials;
        Borrower[0..1] borrower;
    }
    service Score {
        execute lending.CreditAssessmentService.assess;
        inputs { statements = financials borrower }
    }
}
```

An entry is either a case-file item name, or an explicit binding
`<parameter> = <item>(.<feature>)*`. Each parameter of the executed
operation binds, in order: an explicit entry; else a listed item named like
the parameter; else a unique same-named **feature** of a listed class-typed
item (`ticketNo` from `ticket.ticketNo`). The types must agree (the rule-13
`compatible`: equal, or any two numerics; a DTO-typed parameter binds by
name alone). With an `inputs` list every parameter must bind and every entry
resolve — otherwise `E0634`. Without one, the same by-name binding runs over
all case-file items, best-effort: it lowers only when it binds every
parameter and reports nothing otherwise, so existing cases keep compiling.
The `=` form is a service-task form; decision inputs bind by name (`E0634`
on a decision task). Multiplicity is not compared: a many-valued item hands
over its collection.

The artifact carries the result as `ServiceDef.parameters` (one
`{parameter, item, path?}` per operation parameter, in order; sparse). The
reference lowering turns service `parameters` and decision `inputSources`
into engine `Input` parameter mappings and decision `outputTargets` into
`Output` mappings (both compositions are blocking, so outputs are allowed);
a `path` becomes the mapping's FEEL transformation `value.<path>`. The
engine reads each input item when the task starts — an item that is not yet
available faults the start with `TaskMapping`/`InputUnavailable`, so a host
seeds the items a task maps before starting it — hands the values to the
executor as `TaskRequest.inputs`, and writes a decision's outputs back into
the case file. Decision tasks keep the `Process` composition, the executor
registry key consumers already register; moving them to the engine's
`Decision` composition is a follow-up. Changing a mapping is CV5-breaking.

## Timers

A **`timer`** plan item is a CMMN timer event listener (pherolang#464):

```cmmn
case Sla {
    roles {
        role manager;
    }
    timer ReviewOverdue {
        after "PT72H";
    }
    task Escalate {
        performer: manager;
        entry on ReviewOverdue.occur;
    }
}
```

`after "<duration>";` is an ISO-8601 duration — `P[nY][nM][nW][nD][T[nH][nM][nS]]`,
at least one component (`PT72H`, `P1DT12H`, `PT30M`); an optional
`repeat <n>;` declares how many times it fires (a positive count). A missing
or malformed duration, or a non-positive count, is `E0632`; `after`/`repeat`
on any other plan item is `E0604`. A timer is an event listener: it is
armed while its enclosing stage is active (from case start for a top-level
timer) and **occurs** when the duration elapses, so it carries no entry or
exit criteria and no `required;`/`auto;`/`repeats;` (`E0633`, CMMN 1.1
Table 5.24/5.55) and is never `discretionary`. Work reacts to it with
`on <Timer>.occur`.

The artifact carries `{"type": "timer", "value": {"duration": "PT72H",
"repeat": 3}}` (`repeat` omitted for a one-shot timer). The reference
lowering emits the engine's `{"EventListener": {"Timer": {"duration_iso":
"PT72H"}}}`; cmmn-rs timers are caller-driven — a scheduler polls
`CaseEngine::due_timers` and fires `CaseAction::TimerFired`. Two named
generate-time rejections mark today's engine gaps: `repeat` (the engine
defers ISO-8601 `R<n>/` repetition) and a year/month designator (the
engine needs a fixed-length duration). Under the versioning rules a new
timer is additive and a changed duration or repetition breaking (CV1).

## Owned cases

A `.ddd` module may **own** a case file through a `case "<path>";` member
(CM1, [ADR 0014](adr/0014-ddd-applications-own-their-cases.md)): the design
compile runs this surface's engine over the file with the owning application
first in the design bucket, so `import "<root>.ddd" as <alias>` binds the
application being compiled and `execute <alias>.Service.op` resolves against
it with no recompile. The case lands in the design artifact under its module
(`modules[].cases[]`) — see [DDD.md](DDD.md#owned-cases-cm1) for the wire
shape and the artifact-only contract. The same source keeps compiling
standalone with `compile_cmmn_str`.

In both modes the artifact carries a **resolved companion** beside every
reference a consumer acts on, sparse (omitted when the reference did not
join a supplied artifact): `executeRef` on a service task, `invokesRef` on a
decision task, `actorRef` on a role, and `design` on a case-file item whose
class a supplied design shapes.

## Domain lifecycle and events

The domain owns its state and the case owns its work — and the two meet
through the case file (CM2, issue
[#426](https://github.com/yestechgroup/pherolang/issues/426); CM4, issue
[#428](https://github.com/yestechgroup/pherolang/issues/428)).

**Aggregates by identity.** A case-file item typed by an aggregate-root
entity holds the live aggregate **by identity** (`design.byIdentity`), not a
copy; value designs stay by-value. Holding a non-root aggregate member warns
(`E0628`, the pherolang#144 shape) and names the root to hold instead.

**Lifecycle on-parts.** Beyond the standard case-file transitions, an
on-part over such an item may name

- a **machine transition** of its design, by trigger — `entry on
  ticket.approve;` lowers to `{"type": "transition", "value": {item,
  trigger, machine, from, to}}`;
- a **domain event an operation acting on its aggregate emits** — `entry
  on ticket.TicketApproved;` lowers to `{"type": "domainEvent", "value":
  {item, event, operations}}`, the event carrying the design's resolved
  `emittedRefs` companion (contract and owning arm, EV1/EV2) and
  `operations` naming every emitting operation in declaration order
  (pherolang#453).

An operation **acts on** the item's aggregate when it delegates to (or
binds as its body receiver) the design's repository, its `transition`
clause names the design's machine, it is a child-scoped operation of the
root (`children`, named `<Design>.<operation>`), or it is a declared
operation of a service whose only injected repository of the module is the
design's. An event only another aggregate's operations emit is not this
item's lifecycle: watching it is `E0615`.

A transition on-part carries `soleEntry: true` when the trigger is the only
way into its target state — every transition the trigger fires enters
`to`, every transition into `to` carries the trigger, none is a self-loop,
and `to` is not the initial state — so the state becoming `to` *is* the
transition (pherolang#452).

Any other word is the closed-vocabulary `E0615` with a did-you-mean over
the standard transitions, the machine's triggers, and the emitted events.
`when` guards read the machine state like any domain feature, enum-closed
(`ticket.state == TicketState.Approved`; a non-member is an error).

**Repository saves are case-file updates** (pherolang#466). There is no
separate "repository save" on-part, and none is planned: the engine's
sentries see plan-item and case-file transitions only, so a save is observed
the way the reference lowering already observes a machine transition — the
host reflects each save of the by-identity aggregate into the case file. The
aggregate's **first** save is the case-file `create` (`on ticket.create`,
and the case's `start on ticket.create`); every later save is an `update`
(`on ticket.update`, guarded with `when (...)` over the saved state when only
some saves matter). A save that is *also* a machine transition or emits a
domain event can be watched more precisely through those on-parts; a plain
save is exactly a case-file update, which is the only engine-runnable form.

**Events out.** `emits <Event>, ...;` on a milestone (published when it is
reached) or on the case (published when it completes) resolves against the
imported `.evt` contracts (`E0630` unknown, `E0629` on any other plan item);
the artifact carries each as an `EventRef` with its contract (the import as
written), and the case carries the EV3 `emission` producer contract — the
transactional outbox — whenever anything in it emits.

**Events in.** A bare `.evt` on-part is a declared **subscription** of the
case (`subscriptions[]`: the event, its contract, and the watching plan
items) for the consumer to wire to a channel; the union integrity pass warns
when no channel of the application publishes it (`X0018`).

The reference lowering (`phero-backend-cmmn`) maps a `soleEntry`
transition that is its criterion's only on-part, over a single-valued
item, to the case-file `Update` on-part plus the if-part
`<item>.<machine> = "<to>"` (and-ed before any `when`). The host wires it
by reflecting each save of the by-identity aggregate into the case file
(`CaseFileUpdate` with the aggregate's wire state).

Every other lifecycle or event on-part lowers through a **host-raised
listener** (pherolang#452). The engine's sentries see plan-item and
case-file transitions only, and its one host-raised input is a `User` event
listener. So the lowering generates one `User` listener on the case plan
model per distinct external trigger, shared by every criterion watching
it, and watches it with a plan-item `Occur` on-part. A criterion's `when`
stays its if-part. Listener ids are deterministic:

| On-part | Listener id |
|---|---|
| bare `.evt` event `E` | `on_event_E` |
| transition `item.trigger` the case file cannot observe | `on_transition_item_trigger` |
| domain event `item.E` | `on_domain_event_item_E` |

An id that clashes with a plan item, a case-file item, or the plan model
gets a `_2`, `_3`, … suffix. `phero_backend_cmmn::external_listeners`
(`external_listeners_owned` for a design's owned cases) is the host's
**wiring table**: one entry per listener, naming the case, the listener id,
and the trigger — the event; the item, trigger, machine field, and target
state; or the item, event, and emitting operations. The design-artifact
consumer (codegraph, #433) applies `CaseAction::UserEvent` to the
listener's instance when the subscribed `.evt` delivery, the machine
transition, or the emitting operation's outbox row lands. A listener is a
root plan item, armed for the whole case; it occurs **once per case
instance**, so a trigger that lands again is not observed again, and one
that lands before the watching plan item is available is missed, as with
any on-part. `examples/support/support.cmmn` watches both forms:
`TicketSettled` (a `soleEntry` transition, through the case file) and
`RefundRaised` (the `RefundRequested` domain event, through its listener).

In the semantic graph a case and its milestones `emits` their
events, the case `subscribes` to its subscriptions, and lifecycle on-parts
add `triggeredBy` edges.

## Starting a case

A case may name the aggregate event that **starts** an instance (pherolang#463):

```cmmn
import "../examples/support/support.mox"
import "../examples/support/support.ddd" as support

case RefundDesk {
    start on ticket.create;
    case_file {
        Ticket[1..1] ticket;
    }
}
```

`start on <item>.<trigger>;` is a case member, at most one per case. The
item must be a case-file item that holds an aggregate root **by identity**
(`design.byIdentity`, [above](#domain-lifecycle-and-events)), and the trigger
is `create` (the aggregate is created), one of its machine's triggers, or a
domain event an operation acting on the aggregate emits — the criterion
on-part vocabulary of that item, minus the in-case transitions (`update`,
`delete`, ...). Anything else is `E0631`, with the item's vocabulary as help.

The artifact carries it as `CaseDef.start` — `{"item": "ticket", "on":
<OnPart>}`, the on-part resolved exactly like a criterion's
(`caseFile`/`transition`/`domainEvent`). In the semantic graph the case is
`triggeredBy` the case-file item (or event) with `criterion: "start"`.

**Consumer contract.** The engine `CaseDefinition` has nowhere to put a
start trigger — cmmn-rs starts a case only when its host calls
`CaseEngine::start` — so the reference lowering leaves it out of the engine
JSON. The host owns it: when the named event lands for an aggregate
(the repository's first save for `create`; the transition or the emitted
event otherwise), it starts one instance of the case and seeds the item
with a `CaseFileCreate` carrying the aggregate's wire state. Correlating
later events to that instance (by the aggregate's identity) is the host's
concern too. Under the versioning rules adding a start trigger is additive
and changing or removing one is breaking (**CV8**).

## Authorization

A case declares what its work requires with a `requires:` clause (CM3,
issue [#427](https://github.com/yestechgroup/pherolang/issues/427)) — on
the case itself (who may start it), on a human task (who may claim and
complete it), or on a discretionary item (who may plan it):

```cmmn
case RefundDesk {
    requires: RaiseRefund;
    roles {
        role finance;
    }
    discretionary task ApproveRefund {
        performer: finance;
        requires: ApproveRefund;
    }
}
```

Checked whenever the case's `.actor` imports are provided:

| Code | Rule |
|---|---|
| `E0624` | the capability exists in the provided actor models (did-you-mean help) |
| `E0625` | a human task's performer role is bound to an actor that **may** exercise the capability: a `permit` reaches the actor or an `extends` ancestor through a grant or a delegation to it, and no unconditional `forbid` blocks it — a `when` guard is treated as satisfiable (the analytics convention) |
| `E0626` | *(warning)* a service task executes an operation whose `capabilities` no case role's actor may exercise — the automation runs under authority the case's participants lack |
| `E0627` | `requires:` on anything but the case, a human task, or a discretionary item — automated work carries the capabilities of what it executes |

The artifact carries the clause as written (`requires`) plus its resolved
companion (`requiresRef`: the capability and its declaring actor block),
on the case and on each plan item — what a consumer's Cedar enforcement
keys on. In the semantic graph the case and plan-item nodes `carries` their
required capability, so `separation-of-duty` reports the cases exercising
both sides of a pair and `dead-capabilities` the case work a dead
capability strands ([GRAPH.md](GRAPH.md#cross-policy-analytics)).

## Versioning

Cases are long-running: an instance started today may still be open after
the definition changes (CM7, issue
[#431](https://github.com/yestechgroup/pherolang/issues/431)). A case
declares the compatibility contract running instances pin against with
`version` metadata, the shared `.dmn` version shape:

```cmmn
case RefundDesk {
    version "1.0.0";
    roles {
        role triage;
    }
}
```

The version is a strict `MAJOR.MINOR.PATCH` (`E0623` otherwise), carried as
written in the artifact (`CaseDef.version`) — and so in a design artifact's
owned cases — so a consumer can pin running instances to it.

`pherolang artifact check <new.json> --against <old.json>` compares every
case of the checked artifact (a `.cmmn` case artifact, or a design
artifact's owned cases) with the same-named case of the old one and prints
each difference with its rule. The classification is
`phero_backend_cmmn::compat::classify`:

| Rule | Additive | Breaking |
|---|---|---|
| CV1 plan items | a new item that is not `required` (discretionary, optional, a milestone); an item no longer `required` | a new `required` item; a removed or renamed item (a removed case too); a changed kind; an item turned `required` |
| CV2 criteria | a new alternative entry criterion; an entry criterion whose `when` is dropped (relaxed) | a removed entry criterion; an added or changed `when` (tightened); any exit-criterion change |
| CV3 case file | a new optional item (lower bound 0) | a new required item; a removed item; a changed type or multiplicity |
| CV4 roles | a new role | a removed role; a changed actor binding; a changed performer |
| CV5 bindings | — | a changed `execute` or `invokes` binding; a changed parameter binding or input/output mapping |
| CV8 start trigger | a new start trigger | a changed or removed start trigger |

The version rule (`check_versions`) then decides: a breaking change under an
**unchanged major version** is an error (**CV6**) — bump the major; a
breaking change between definitions that do not both declare a version
cannot be vouched for (**CV7**). Additive and unchanged cases always pass.
A removed rather than renamed item is reported the same way (the artifact
cannot tell the two apart), which is the safe reading for a running
instance.

The whole report is public: `phero_backend_cmmn::compat::report(old, new)`
returns the `CompatReport` the CLI prints — its info lines (stdout) and
error lines (stderr, after `error: <file>: `) in order, plus the
`compatible` verdict — so a host classifies case versions without the CLI
(pherolang#471).

## Tooling

```sh
pherolang fmt file.cmmn            # canonical layout (also --check)
pherolang check tests/conformance/ # directory batch: every surface, then the union integrity pass per application
pherolang ir file.cmmn -o case.json        # the CmmnModel artifact
pherolang artifact check case.json         # classifies + lint-checks the artifact
```

**The cmmn-rs backend** (`phero-backend-cmmn`) lowers a compiled `CmmnModel`
plus its domain model into the engine's `CaseDefinition` JSON — the case
file items (multiplicity vocabulary, domain-class features as properties),
a synthetic root stage, generated sentries, `User` tasks with
`requiredRole`, service tasks and decision tasks as `Process` compositions
keyed by their binding (the `execute` reference and the **authored**
`invokes` name respectively — the engine's executor-seam `processRef`) with
their resolved parameter mappings ([above](#service-task-inputs)), timers as
timer event listeners, and
discretionary tasks as planning tables. `when` conditions translate
phero-expr → FEEL within a documented subset (`&&`→`and`, `size()`→`count`,
`case_file.x`→`x`, `if/then/else`, and an item-level `x == null` → `x = {}` — the engine surfaces an uncreated case-file item as an empty context, never `null` — …); a feature of an optional (`[0..1]`) case-file item is testable through `?.` and `?:`: `a?.b` → `a.b` (FEEL paths already propagate `null`) and `a ?: b` → `(if a = null then b else a)`, and a domain enum literal `EnumName.Member` → the string `"Member"` the case file holds, so `(agreement?.status ?: Status.Draft) == Status.Signed` lowers and evaluates (pherolang#504); everything outside the subset is a
**named generate-time error** (the Cedar-backend convention), as are the
two engine gaps the surface accepts today: bare `.evt` event on-parts (the
engine's `OnPart` is plan-item/case-file transitions only) and plan-item
predicates inside `when` conditions (the engine evaluates if-parts against
the case-file scope alone).

**The engine gate** (pherolang#432): `cmmn-rs` is a rev-pinned
dev-dependency of `phero-backend-cmmn` only (the `cedar-policy` precedent —
the backend never links the engine). `crates/phero-backend-cmmn/tests/engine.rs`
deserializes every committed `CaseDefinition` golden with the engine's own
`deserialize_case_definition` (parse, validate, rehydrate the FEEL if-parts),
builds a `CaseEngine` from it, and drives the `lending` and `support` cases
through a smoke scenario (triage → the designed service through the
executor seam). A new `*.case.json` golden must join that suite's list — a
drift test fails otherwise — so every lowering this backend pins is one the
engine actually runs.

## Conformance

The canonical fixture set lives in `tests/conformance/cmmn/`:
`lending.cmmn` (the case above, over `lending.mox`/`lending.evt`/
`lending.actor`/`lending.ddd`) compiles clean, byte-matches the
`lending.cmmn.json` artifact golden, and round-trips through `from_json`
(`crates/phero-driver/tests/cmmn_golden.rs`); the backend lowers the same
artifact to the engine's `CaseDefinition` JSON, byte-pinned at
`lending.case.json` (`crates/phero-backend-cmmn/tests/generate.rs`).
`decision.cmmn` (the decision-task fixture, over `decision.mox` and
`decision.dmn`) pins the `decision` kind end to end — binding, resolution,
universe — with its own `decision.cmmn.json` artifact golden and the
exact-diagnostic negative tests in the same suite. The `examples/` side
ships `support.cmmn` — the full-stack example whose imports span all five
buckets, whose `execute` binding names a real `support.ddd` service
operation, and whose decision task invokes `support.dmn`'s
`RefundDecisions.AssessRefund` service — byte-pinned under
`examples/artifacts/` (`examples_artifacts.rs`, plus the engine-definition
golden in `phero-backend-cmmn`'s examples test). The CI fmt gate covers
`tests/conformance/cmmn/*.cmmn` and `examples/*/*.cmmn`. Regenerate goldens
with `PHERO_UPDATE_FIXTURES=1 cargo test --workspace`.
