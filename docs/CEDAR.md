# The Cedar backend

`phero-backend-cedar` lowers the authorization dimension to
[Cedar](https://www.cedarpolicy.com/): per `actors` block, one policy set
(`<Block>.cedar`) and one JSON schema (`<Block>.cedarschema.json`). Every
generated pair is validated by the real `cedar-policy` crate in strict mode
in CI (a dev-dependency only — the backend never links Cedar). This document
is the consumer contract: the entity and action shapes, the type mapping,
and what the host must put in each request's context.

## Actor blocks

- **Namespace** = block name. One entity type per actor; `extends` becomes
  `memberOfTypes` pointing at the parent's qualified type.
- One entity type per capability class, shaped as a `Record` of its
  primitive-typed stored attributes (see [Type mapping](#type-mapping)).
- One action per capability. `principalTypes` are the actors whose authority
  reaches the action — a direct grant entry (permit or forbid), one
  inherited along `extends`, or a delegation addressed to the actor or an
  ancestor — in actor declaration order.
- **Policies**: one per effect entry per actor holding the entry's
  authority (the granted actor plus every `extends` descendant, because
  Cedar's `is` is an exact-type match), in IR order, with fully
  parenthesized `when { ... }` conditions over `resource.<feature>`.
  Obligations join into one `@obligation("a,b")` annotation. `cedar { ... }`
  entries are spliced verbatim.
- Static delegations surface only as evidence comments
  (`// delegation Name: from -> to (N capabilities)`, then ` purpose: <P>`
  and ` sessions: <Capability>=<kind>, ...` when present); the gateway
  enforces them. A [data-backed delegation](#data-backed-delegations)
  (`via`) appends ` via: <GrantRecord>` and is enforced: one permit per
  delegated entry per actor holding the delegate's authority.

## The request context contract

The host fills `context` on each request. An attribute appears in an
action's schema context only when a generated policy for that action reads
it, and it is then **required** — a request without it fails strict request
validation instead of silently widening or narrowing a grant.

| Attribute | Type | Present on | Meaning |
|---|---|---|---|
| `sessionKind` | `String` | actions with a `human`/`agent` grant entry | the kind of session the request was authenticated as: `"human"` or `"agent"` |
| `performed` | `Set<String>` | actions guarded by a `never_both` forbid | the capability names the principal has already exercised — on the resource for an actor-block action, in the case instance for a `Cases` verb |
| `delegations` | optional `Record` of optional grant records, one per data-backed delegation | actions a data-backed delegation permits | the grant record the host matched for this request, under the delegation's name; omitted (or `{}`) when none matches; see [Data-backed delegations](#data-backed-delegations) |
| `today` | optional `datetime` extension | actions a data-backed delegation permits whose `while` reads `today` | the current date, e.g. `{"__extn": {"fn": "datetime", "arg": "2026-12-15"}}`; without it the delegated permits do not apply |

The host owns the history behind `performed`: Cedar evaluates one request
at a time and keeps no state, so separation of duty is exactly as strong as
the history the host records.

### `never_both`

A `never_both { A, B }` group (pherolang#468) lowers to one forbid per
ordered pair, after a review-evidence comment:

```cedar
// never_both: RaiseRefund, ApproveRefund

forbid(principal, action == Support::Action::"ApproveRefund", resource) when { context.performed.contains("RaiseRefund") };

forbid(principal, action == Support::Action::"RaiseRefund", resource) when { context.performed.contains("ApproveRefund") };
```

A side no principal reaches gets no forbid (it would be vacuous under
default-deny, and strict validation refuses a policy no request can match).
The driver still checks the group statically over grants and delegations.

### Session kinds

A `permit human X` / `forbid agent X` entry (pherolang#469) lowers to a
policy gated on the session kind, joined with the entry's own condition:

```cedar
permit(principal is Payroll::Finance, action == Payroll::Action::"SubmitPayRun", resource is Payroll::PayRun) when { context.sessionKind == "human" && ((resource.amount <= 1000)) };
forbid(principal is Payroll::Finance, action == Payroll::Action::"IngestHours", resource is Payroll::PayRun) when { context.sessionKind == "agent" };
```

An `any` entry (the default) is emitted exactly as before: no gate, and an
action whose entries are all `any` keeps an empty context.

### Data-backed delegations

A delegation with a `via` clause (pherolang#501,
[LANGUAGE.md](LANGUAGE.md#data-backed-delegations)) lowers to permits gated on
the grant record the host supplies:

```cedar
// delegation AdvisorRead: Owner -> Advisor (2 capabilities) purpose: AdvisoryServices via: AdvisorAccess

@obligation("audit")
permit(principal is Leave::Advisor, action == Leave::Action::"ReadLeaveBalance", resource is Leave::LeaveBalance) when { context has delegations && context.delegations has AdvisorRead && context.delegations.AdvisorRead.advisorFirm == principal.member && context.delegations.AdvisorRead.clientOrganization == resource.organization && context.delegations.AdvisorRead.scope.contains("ReadLeaveBalance") && context has today && (((context.delegations.AdvisorRead.accessStatus == "Active") && (context.delegations.AdvisorRead.expiresOn >= context.today))) };
```

(The full pair is the golden
[`tests/conformance/cedar/Leave.cedar`](../tests/conformance/cedar/Leave.cedar).)

The host's part of the contract:

- **Principal.** An actor with a `member of` class (its own or an
  ancestor's, declared in any actors block in view — the artifact's or the
  domain's inline ones) has a required `member: String` attribute: the id
  of the instance the session acts for (the advisor's firm). Cedar entity
  types are namespaced per block, so the delegation's `to` actor must be
  declared in the delegation's own block; re-declaring it there pools with
  its other declarations, and a delegate missing from the block is a
  generate-time error naming the delegation.
- **Resource.** A class a data-backed delegation reaches gains its tenant
  reference as a `String` attribute holding the referenced id (here
  `organization`, the `tenants` binding the artifact records).
- **Context.** `context.delegations` is optional: a request that carries
  no delegated authority (the owner acting on its own grant) omits it.
  Under the delegation's name the host puts the grant record it found for
  (the principal's `member`, the resource's tenant), or nothing.
  The record carries the `grantee` and `grantor` ids, the `scope` set
  (`Set<String>` of capability names; an enum scope sends its literal
  names), and every attribute the `while` condition reads. `context.today`
  is declared, optional, when a `while` reads `today`; the gate tests it
  with `has`, so a request without it fails closed — the delegated permits
  do not apply.

The policy re-checks the host's lookup: the record must bind *this*
principal's `member` and *this* resource's tenant, so a host that passes the
wrong grant is denied rather than trusted. The `while` condition renders
over the record: `date` attributes and `today` are Cedar `datetime`s
(compared with Cedar's overloaded `<`/`<=`/`>`/`>=`; arithmetic is a named
rejection), date literals render `datetime("YYYY-MM-DD")`, enum attributes
are `String`s, and `Enum.Literal` renders the literal's name. A `while`
that reads an optional, many-valued, derived, or reference feature is a
generate-time error naming the delegation — Cedar has no null. An entry's
own `when`, session kind, and obligations join the gate as on a grant.

A list endpoint cannot ask Cedar per row; the same join lowers to a SQL row
filter from the artifact alone (the delegation's `via` class, `grantee`,
`grantor`, `while`, `scope`, and per-capability `tenants`).

## Type mapping

| Phero Lang primitive | Cedar attribute type |
|---|---|
| `String`, `char` | `String` |
| `int`, `long`, `short`, `byte` | `Long` |
| `boolean` | `Boolean` |
| `float`, `double` | `{"type": "Extension", "name": "decimal"}` (pherolang#470) |
| `Date` | not a resource attribute; a data-backed delegation's grant record maps it to the `datetime` extension |

References, containments, enums, datatypes, and derived features are not
attributes. A `when` condition naming a non-attribute is a generate-time
error naming the capability.

Cedar's `decimal` holds four fractional digits in the range
`-922337203685477.5808`..`922337203685477.5807`. The host builds a decimal
attribute as `{"__extn": {"fn": "decimal", "arg": "0.0725"}}` (or with the
`decimal("…")` constructor) and rounds values with more precision itself.

## Conditions

Conditions are restricted to a decidable subset: literals, bare names of
primitive attributes, unary/binary operators, and parentheses. Anything else
(`let`, `if`, lambdas, collection algebra, `?.`, `?:`, `null`, list
literals, operation and function calls, date literals) is a generate-time
error naming the capability and the construct — Cedar has no null, so
silent mismatches are refused loudly.

Rendering is type-directed where Cedar needs it:

| Source | Cedar |
|---|---|
| `rate == 1.5`, `rate != 1.5` | `(resource.rate == decimal("1.5"))` — equality stays an operator |
| `rate < 0.5` / `<=` / `>` / `>=` | `resource.rate.lessThan(decimal("0.5"))` / `lessThanOrEqual` / `greaterThan` / `greaterThanOrEqual` |
| a float literal | `decimal("…")`; a negated literal folds in: `decimal("-1.25")` |
| an integer literal beside a decimal | promoted to `decimal("N.0")` (defensive: the type checker's rule L2 already rejects mixing) |

Named rejections, each a generate-time error naming the capability:

- a decimal literal with more than four fractional digits, or outside the
  decimal range;
- arithmetic (`+`, `-`, `*`) or negation on a decimal value — Cedar's
  decimal has comparison methods only;
- comparing a decimal with an integer-valued expression that is not a
  literal (Cedar cannot convert a `Long` to a decimal);
- division `/` anywhere — Cedar has no division operator.

## The case layer

`generate_cases(actors, cases)` (pherolang#468) lowers the authorization a
`.cmmn` case declares — its roles and `requires:` clauses — into
`Cases.cedar` and `Cases.cedarschema.json`, namespace `Cases`.
`pherolang gen cedar x.actor y.cmmn … -o DIR` writes them beside the actor
block's pair; every `.cmmn` given joins the one `Cases` policy set.

The schema declares only the `Cases` namespace and names principal types of
the actor blocks' namespaces (`Support::Agent`), so a host loads it
**together with** the `<Block>.cedarschema.json` fragments (one JSON object
holding every namespace). Actor types are reused, never redeclared.

### Entities

| Entity | Shape | Meaning |
|---|---|---|
| `Cases::Case` | `{definition: String}` | a running case instance; `definition` is the case's declared name |
| `Cases::PlanItem` (`in [Case]`) | `{definition: String, name: String, kind: String}` | a plan item of an instance; `name` is the declared plan-item name, `kind` the host's label (`task`, `service`, …) — informational, no policy reads it |
| `Cases::System` | — | the engine, completing automated work |

### Verbs

Every policy is scoped to one case with `resource.definition == "<Case>"`
(and to one item with `resource.name == "<Item>"`).

| Action | Resource | Permitted principals |
|---|---|---|
| `StartCase` | `Case` | holders of the case's `requires:` capability; none when the case declares none |
| `ReadCase` | `Case` | the actor bound by each case role (and its `extends` descendants) |
| `ClaimTask`, `CompleteTask` | `PlanItem` | for a human task: the performer role's actor types, narrowed to holders of the item's `requires:` capability when it declares one; holders alone when there is no performer; none when neither is declared |
| `PlanItem` | `PlanItem` | a discretionary item: the same rule as claiming |
| `CompleteTask` | `PlanItem` | `Cases::System` for service tasks, decision tasks, and milestones |

**Holders** of a capability are the actor types a grant entry on it reaches
— the granted actor plus its `extends` descendants — mirroring the entry:
a `forbid` entry becomes a forbid of the verb, and a `human`/`agent` entry
gates on `context.sessionKind`. Every capability-derived policy carries
`@requires("<Capability>")`. A grant's `when` condition reads the
capability's domain class, not the case, so it is **not** evaluated here:
the annotation names the capability whose actor-block authorization the
host also checks when the work touches the domain resource. Delegations,
as in the actor blocks, are the gateway's.

A verb no case permits anyone keeps an empty `principalTypes`, and a
missing performer or `requires:` is recorded as a default-deny comment.

`never_both` applies per case with the same `context.performed` pattern:
for each ordered pair, the case work requiring the guarded capability (the
case's own `StartCase`, or an item's claim/complete/plan verbs) is
forbidden to a principal whose case history contains the other:

```cedar
forbid(principal, action == Cases::Action::"ClaimTask", resource is Cases::PlanItem) when { resource.definition == "RefundDesk" && resource.name == "ApproveRefund" && context.performed.contains("RaiseRefund") };
```
