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
- Delegations surface only as evidence comments
  (`// delegation Name: from -> to (N capabilities)`, then ` purpose: <P>`
  and ` sessions: <Capability>=<kind>, ...` when present); the gateway
  enforces them.

## The request context contract

The host fills `context` on each request. An attribute appears in an
action's schema context only when a generated policy for that action reads
it, and it is then **required** — a request without it fails strict request
validation instead of silently widening or narrowing a grant.

| Attribute | Type | Present on | Meaning |
|---|---|---|---|
| `sessionKind` | `String` | actions with a `human`/`agent` grant entry | the kind of session the request was authenticated as: `"human"` or `"agent"` |

### Session kinds

A `permit human X` / `forbid agent X` entry (pherolang#469) lowers to a
policy gated on the session kind, joined with the entry's own condition:

```cedar
permit(principal is Payroll::Finance, action == Payroll::Action::"SubmitPayRun", resource is Payroll::PayRun) when { context.sessionKind == "human" && ((resource.amount <= 1000)) };
forbid(principal is Payroll::Finance, action == Payroll::Action::"IngestHours", resource is Payroll::PayRun) when { context.sessionKind == "agent" };
```

An `any` entry (the default) is emitted exactly as before: no gate, and an
action whose entries are all `any` keeps an empty context.

## Type mapping

| Phero Lang primitive | Cedar attribute type |
|---|---|
| `String`, `char` | `String` |
| `int`, `long`, `short`, `byte` | `Long` |
| `boolean` | `Boolean` |
| `float`, `double` | `{"type": "Extension", "name": "decimal"}` (pherolang#470) |
| `Date` | not an attribute (Cedar has no date type) |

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
