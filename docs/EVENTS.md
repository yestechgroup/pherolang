# Event contracts (.evt)

> **Learning the language?** Start with the [event contracts
> guide](guide/evt/overview.md): overview, concept, reference, and a how-to,
> written for people using the language. This page is the engineering
> contract.

## Overview

A transport-independent event-contract layer over `.mox` domain models. The
domain model defines the data; the `.evt` contract declares the **events**
flowing through the system (named contracts with typed payload fields), the
**channels** that publish them, and the **subscriptions** that deliver event
sets to named consumers — with nothing about brokers, wire encodings, or
delivery guaranteed. Parsed by **phero-syntax** (`parse_evt`, the chumsky
parser) at compile time, lowered and validated by **phero-driver**
(`compile_evt_str`) against the imported domains, and emitted as the
versioned `phero_ir::events::EventModel` artifact (the phero-ir crate).

The `.evt` DSL lives alongside the `.mox` domain model as a *complementary*
input: an event never declares types of its own — its payload fields resolve
against the classes, enums, datatypes, interfaces, and vocabularies the
imported domains declare. Downstream consumers ingest the artifact exactly
like the `ActorModel` and `DddModel` artifacts. **No in-tree backend exists
yet**: CloudEvents and AsyncAPI generation are the planned consumers of this
artifact and are not implemented — the artifact carries the *declarations*
those generators need (CloudEvents attributes, delivery policy, governance
metadata, filters), never their execution.

The normative contract — entry points, resolution semantics, and the
validation rules — is documented on `phero_driver::compile_evt_str`; this page
is the language reference.

---

## Artifact wire format

`EventModel` is a standalone, versioned wire artifact following the phero-ir
[wire format contract](BACKENDS.md) (see also the `phero_ir::events` module
docs):

- Versioned independently of the domain-model marker via
  **`EVENT_MODEL_FORMAT_VERSION`** (= 2), the `ActorModel` precedent.
  `EventModel::from_json` rejects absent/wrong versions with
  `IrError::UnsupportedFormatVersion` (an absent version reports as 0).
- All struct field names serialize as `camelCase` (`formatVersion`,
  `events`, `channels`, `subscriptions`). There
  are no tagged enums in this artifact: a publication is exactly
  `{"event": "<name>"}`, and a subscription's consumer is a bare string.
  In a checked application the name must resolve: `pherolang check <dir>`
  runs the union integrity pass (`phero_driver::check_integrity`, register
  row **V12**) over the import-connected application and errors when a
  consumer names no declared `.deploy` component — a dead inbox, not a
  valid contract. Checking the contract alone stays per-surface and
  silent.
- Payload fields reuse the domain IR's `TypeRef` (adjacent tagging:
  `{"type": "class", "value": {...}}`), serialized under the `"type"` key —
  there is no parallel wire-level type shape.
- Names are plain strings at this layer: `publishes` entries and
  `events` lists reference events *by name*; resolving them is a
  driver/consumer concern, never a wire concern. The production side is
  the `.ddd` service operation's `emits` clause (`docs/DDD.md`) and the
  `.dmn` decision's `emits` block (`docs/DMN.md`): a compile with the
  contracts provided validates existence (the design's rule 23, `E0255`;
  the decision surface's rule 14, `E0215`) and stamps the resolved
  contract identity on the reference; the union integrity pass keeps the
  union-wide checks — existence for artifact pools assembled without a
  compile-time bucket (X0003), and coverage (X0004).
- The slice-2 delivery model rides under the same discipline: an event's
  `owner`/`classification`/`retention` strings, `pii` array, and
  `cloudEvents` object (`{"type": ..., "source": ..., "subject": ...}` —
  the `"type"` key renamed for serde, `subject` omitted when absent), and
  a subscription's `when` string plus `delivery` object
  (`{"mode": "at_least_once", "maxAttempts": 5, ...}`) are all omitted
  when absent (see [Delivery model & governance](#delivery-model--governance-slice-2)).
- Unknown fields are ignored on deserialize; every field added after v1
  must keep the `#[serde(default)]` + skip discipline (the optional
  `version` is omitted when absent; so are the `scope` keys — a
  channel/subscription without a scope clause serializes byte-identical to
  the pre-scope format, and so does a contract without `publish` mappings —
  the version stays 2).
- The integration mappings ride as a sparse root `mappings` array
  (pherolang#462): `{"from": "<domain event>", "to": "<integration event>",
  "bindings": [{"field": ..., "expr": ...}]}`, one binding per field of
  `to` in its field order, the same-named implicit ones included (see
  [Integration events](#integration-events)).

Minimal artifact: an empty model serializes as exactly `{"formatVersion":2}`.

```rust
let compilation = phero_driver::compile_evt_str("orders.evt", source, &domains, &phero_driver::DomainImports::default());
let json = compilation.model.unwrap().to_json_pretty()?; // versioned artifact
let model = phero_ir::events::EventModel::from_json(&json)?; // version-gated reload
```

Excerpt of the committed golden artifact
(`tests/conformance/events/orders.evt.json`) — the fully-loaded event and
the `billing` subscription show every slice-2 shape:

```json
{
  "formatVersion": 2,
  "events": [
    {
      "name": "OrderPlaced",
      "version": "1.0.0",
      "fields": [
        { "name": "orderId", "type": { "type": "primitive", "value": "string" } },
        { "name": "total", "type": { "type": "primitive", "value": "int" } },
        { "name": "status",
          "type": { "type": "enum",
                    "value": { "package": "nz.example.orders", "name": "OrderStatus" } } }
      ],
      "owner": "order_team",
      "classification": "confidential",
      "retention": "7y",
      "pii": ["orderId"],
      "cloudEvents": {
        "type": "nz.example.orders.orderplaced.v1",
        "source": "/orders",
        "subject": "{orderId}"
      }
    }
  ],
  "channels": [
    { "name": "orders",
      "scope": "account",
      "publishes": [ { "event": "OrderPlaced" }, { "event": "OrderCancelled" } ] }
  ],
  "subscriptions": [
    { "name": "billing",
      "events": ["OrderPlaced", "OrderCancelled"],
      "consumer": "billing_service",
      "scope": "account",
      "when": "orderId != \"\"",
      "delivery": {
        "mode": "at_least_once",
        "maxAttempts": 5,
        "backoffSeconds": 10,
        "timeoutSeconds": 30,
        "deadLetter": "orders"
      } }
  ]
}
```

---

## Philosophy

1. **Transport-independent contracts** — events, channels, and
   subscriptions say nothing about brokers or encodings; a backend chooses
   the transport (CloudEvents, AsyncAPI, MQTT topics, ...) exactly the way
   the `.ddd` search projection leaves the engine to the backend.
2. **Validated against the real domain** — payload field types type-check
   against the imported `.mox` models; a typo'd type is a compile error,
   not a silent generation mismatch.
3. **Names as authored** — the artifact keeps every reference exactly as
   written; consumers resolve `publishes` and `events` names against the
   declaring file.
4. **Declarations, not behaviors** — the delivery model (slice 2) is
   exactly as far as the contract goes: delivery policy, governance
   metadata, CloudEvents attributes, and filters are *declarations the
   artifact carries for consumers*. Webhook targets are runtime/tenant
   data and are deliberately **not modeled** — the DSL stays
   transport-independent (see the slice-2 scoping notes below).

---

## Grammar

The normative EBNF for the `.evt` surface lives exactly once, in the parser
module docs under [*`.evt` event-contract
sources*](https://docs.rs/phero-syntax/latest/phero_syntax/parser/index.html)
(`crates/phero-syntax/src/parser/mod.rs`) — the single authority for `evt_file`,
`evt_import`, `event_decl`, `field`, `channel_decl`, `publishes_entry`, and
`subscription_decl`; this page keeps only the language-level rules.

Language-level rules:

- **`event <name> (version "<X.Y.Z>")? { <member>* }`** — a named contract
  with its typed payload fields (`name: Type;`, one per line). The
  `version` is a **strict `MAJOR.MINOR.PATCH`** (`E0650` otherwise; the
  text is kept verbatim): it is the event's compatibility contract, which
  `pherolang artifact check --against` compares (see [Versions and
  compatibility](#versions-and-compatibility)). Members may appear in
  any source order; the formatter canonicalizes them to fields →
  governance → `cloudEvents`.
- **Governance lines** (inside an event body, each ending in `;`):
  `owner <bare-name>;`, `classification <word>;`, `retention
  "<period-string>";` — three verbatim labels the driver never interprets
  (the retention period is whatever string the source authored, e.g.
  `"7y"` kept as `7y`), and `pii [ <payload-field>* ];` — the payload
  fields carrying personal data (every entry must name a field of the same
  event).
- **`cloudEvents { type "<string>" source "<string>" (subject "<string>")? }`**
  — the CloudEvents attribute declarations. Once the block is present,
  `type` and `source` are required and must be non-empty; `subject` is
  optional. When present, the declarations are **authoritative** for a
  downstream generator (see the slice-2 section). The entries carry no `;`
  — the block's grammar is bracket-only.
- **`publish <DomainEvent> as <IntegrationEvent> { <field> = <expr>; ... }`**
  — an integration mapping (pherolang#462): see [Integration
  events](#integration-events). `publish` is a contextual word, never the
  `publishes` keyword.
- **`channel <name> ("of" <scope>)? { publishes <event>; ... }`** — a
  named channel with the events published on it. A `publishes` entry is
  channel membership, nothing more. The optional `of` clause names the
  channel's **scope**: the topic-template dimension its topics are
  parameterized by — traderX's `/accounts/{id}/trades` family declares as
  `channel account-trades of accounts { ... }`, the transport binding the
  `{id}` segment to the consumer's slice.
- **`subscription <name> { events [ <event>* ] consumer <name>
  ("scope" <name>)? ("when" (...))? (delivery {...})? }`** — a named
  delivery rule: the listed events go to the one consumer, optionally bound
  to one slice of a scoped topic family (`consumer web_front_end_angular
  scope accounts`), optionally filtered by a `when` condition, and
  optionally carrying a delivery policy. The clauses are a fixed chain in
  the canonical order `events` → `consumer` → `scope` → `when` →
  `delivery`. Inside the list, the contextual `consumer` word ends the
  list, so a missing `]` never swallows the consumer line.
- **`when ( <expression> )`** — a subscription filter whose interior is
  raw phero-expr text (stored verbatim). The driver types it **boolean**
  against *every* event in the subscription's list — a filter is a routing
  decision per event, so a field absent from any subscribed event is an
  error by design (rule 13 below).
- **`delivery { mode <word>; (maxAttempts <int>;)? (backoffSeconds
  <int>;)? (timeoutSeconds <int>;)? (deadLetter <channel>;)? }`** — the
  per-subscription delivery policy. `mode` is required once the block is
  present and must be one of `at_most_once`, `at_least_once`,
  `effectively_once`; the three tuning knobs must be positive; the
  dead-letter reference must name a channel declared in the same file.
- **Field types** are a phero-syntax primitive (`String`, `int`, ...) or any
  declared domain kind — class, enum, datatype, interface, vocabulary —
  resolved against the imported domains (below).
- **Imports come first**: `import "<path>"` (no trailing `;`, the `.actor`
  production) must precede the first declaration; a later `import` is a
  reported, recovered syntax error. Duplicate imports are a driver concern,
  not a syntax error (the CLI reads the file once).
- The four declaration kinds may be **interleaved** in any order; the
  artifact groups them per kind and the formatter canonicalizes to
  import → event → publish → channel → subscription order (source order
  kept within a kind).
- **Keywords and contextual words**: `event`, `channel`, `publishes`,
  `subscription` are real keywords of the shared chumsky lexer — reserved
  in `.mox`, `.actor`, and `.ddd` sources too, escapable with `^` like
  every keyword. `when` is the shared real condition keyword. Everything
  else the new clauses use is **contextual** — ordinary identifiers special
  only in their clause/block positions: `owner`, `classification`,
  `retention`, `pii`, `cloudEvents` as event-body member introducers;
  `type`/`source`/`subject` inside the `cloudEvents` block (`type` is the
  real `.mox` datatype keyword and stays usable as a payload field name —
  the qname-segment rule); `delivery` as a subscription clause (reserved
  right after the consumer name — `scope ^delivery` escapes);
  `mode`/`maxAttempts`/`backoffSeconds`/`timeoutSeconds`/`deadLetter`
  inside the `delivery` block; and the slice-1 words `events`, `consumer`,
  `of`, `scope`. Escaped forms (`^owner`, `^delivery`, ...) never match.
- Webhook targets remain a **deliberate exclusion** — runtime/tenant data,
  not contract syntax (see the slice-2 section). Event fields stay plain
  typed fields — no constraints, facets, `readonly`/`id`, or
  multiplicities.

---

## Resolution & validation

Payload field types resolve against the **union namespace of the imported
domains** (the same rule multi-file `.mox` compiles follow): the
`phero-syntax` primitives resolve everywhere; every other reference follows
the `.mox` cross-package rules (a bare single-segment name must be unique
across all domain packages; a qualified `pkg.Name` must match exactly one
package — ambiguity and unknown names report through the same diagnostics
the `.mox` and `.ddd` surfaces use).

Validation rules (any error-severity diagnostic anywhere — the contract
file or an imported domain — drops the artifact; warnings do not):

1. **Syntax** — parse errors are reported against the `.evt` file.
2. **Imports** — every `import "<path>"` must name a provided domain, else
   `E0328 imported file "<path>" was not provided`.
3. **Field types** — a payload field type that is neither a primitive nor
   resolvable in the domain namespaces errors as `E0303 unknown type 'X'`.
4. **Publications** — every `publishes X` entry must name an event declared
   in the same file, else `unknown event 'X' on channel 'C'`.
5. **Subscription events** — every entry of a subscription's `events [...]`
   list must name an event declared in the same file, else
   `unknown event 'X' in subscription 'S'`.
6. **Uniqueness** — event, channel, and subscription names are unique
   within the file (`duplicate event 'X'` / `duplicate channel 'X'` /
   `duplicate subscription 'X'`, each with help `'X' is already declared in
   this file`), and payload field names are unique within their event
   (`duplicate payload field 'x' in event 'Y'`).
7. **Subscription shape** — an empty `events [...]` list errors as
   `subscription 'S' subscribes to no events`; an empty consumer errors as
   `subscription 'S' names an empty consumer` (only reachable through
   parser recovery, whose syntax error fires alongside — both name the
   subscription, so the pairing is deterministic).
8. **CloudEvents attributes** — once an event carries a `cloudEvents`
   block, its `type` and `source` must be non-empty
   (`cloudEvents type on event 'X' must not be empty` / the `source`
   twin). When present, the declarations are authoritative for a
   downstream generator — they override any derived `type`/`source`
   mapping (the generator's integration seam, below).
9. **Governance `pii`** — every `pii` entry must name a payload field of
   the same event (`unknown payload field 'x' in pii of event 'Y'`). The
   `owner`/`classification`/`retention` lines are never validated beyond
   syntax — verbatim labels.
10. **Delivery mode** — the `mode` entry must be one of the three
    vocabulary words `at_most_once`, `at_least_once`, `effectively_once`
    (`unknown delivery mode 'x' on subscription 'S'`, help listing them).
11. **Delivery tuning knobs** — `maxAttempts`, `backoffSeconds`, and
    `timeoutSeconds` must be positive (`'maxAttempts' on subscription 'S'
    must be positive`; likewise the other two).
12. **Dead-letter channel** — the `deadLetter` entry must name a channel
    declared in the same file (`unknown dead-letter channel 'x' on
    subscription 'S'`).
13. **Subscription `when`** — the filter's interior (sliced strictly inside
    the parens, trimmed) must parse as a phero-expr condition and type
    `boolean` against **every** event in the subscription's `events [...]`
    list. The expression is typed with a synthetic per-event class — the
    subscribed event's payload fields as the implicit `self`, registered
    over the imported domains' class union (`DomainTypes::insert_class`,
    never a fake `Model`). A field absent from any subscribed event is an
    error **by design**: a filter is a routing decision per event, and an
    event without the field cannot be routed (the help names the
    subscription and, for per-event failures, the event). A parse failure
    leaves the filter out of the artifact; a type failure still lowers the
    verbatim interior (the `.cmmn` precedent) — the artifact drops on any
    error either way.
14. **Event versions** — an event's `version` must be a strict
    `MAJOR.MINOR.PATCH` (`E0650 invalid version 'v' on event 'E'`).
15. **Mapping events** — both sides of a `publish X as Y` are events
    declared in the file (`E0651 unknown event 'X' in publish mapping`).
16. **One step** — a mapping is a single anti-corruption step: `X` and `Y`
    differ, an integration event has one source, and no event is both a
    mapping's source and another's target (`E0652 event 'Y' cannot be
    published from 'X'`, help naming the reason).
17. **Complete bindings** — every field of `Y` is bound exactly once:
    explicitly, or implicitly by a same-named, same-typed field of `X`
    (`E0653 … leaves field 'f' unbound` / `binds unknown field 'f'` /
    `binds field 'f' twice`).
18. **Typed bindings** — a binding is a phero-expr typed against `X`'s
    payload (the rule-13 synthetic per-event class), and must have the
    field's type (`E0654 publish 'X' as 'Y': binding for 'f' expects …`).
19. **Internal events** — a mapped domain event `X` never leaves the
    boundary: no channel publishes it and no subscription names it
    (`E0655 event 'X' is internal (published as 'Y') and cannot be
    published on channel 'C'` / `… subscribed by 'S'`).

Scope labels are **never** validated: a channel's `of <scope>` clause and
a subscription's `scope <name>` binding are opaque topic-template labels
carried verbatim into the artifact (`ChannelDef::scope` /
`SubscriptionDef::scope`) — no resolution, no uniqueness, no cross-checks.
Interpretation (which payload field carries the key, which transport
segment it binds) is a consumer/backend concern, never a driver concern.
The same is true of the governance labels (`owner`, `classification`,
`retention`) and the CloudEvents attribute *values*: stored verbatim,
never interpreted.

Diagnostics are ordered deterministically: the contract file's parse
diagnostics first, then the import errors, then each domain's own
diagnostics (import order), then the contract's semantic diagnostics
grouped by declaration kind — events, then mappings, then channels, then
subscriptions — each group in source order, matching the artifact's
declaration order (the internal-event checks, rule 19, close the list).
Within an event: its fields (source order), then `pii`, then
`cloudEvents`; within a subscription: its `events [...]` list, then
`when`, then `delivery`. Every diagnostic is tagged with its file's path,
so hosts (and the CLI) render them grouped per file. On any error the
result's `model` is `None`; `domains_model` still carries the imported
domains when they lowered.

---

## CLI usage

```
pherolang check orders.evt                  # validate contract + imported domains
pherolang ir orders.evt -o orders.evt.json  # emit the EventModel artifact
pherolang fmt --check orders.evt            # canonical formatting gate
pherolang artifact check orders.evt.json    # validate the serialized artifact
```

Try it on the canonical fixture from the repository root:

```
cargo run -p phero-cli -- check tests/conformance/events/orders.evt
cargo run -p phero-cli -- ir tests/conformance/events/orders.evt -o orders.evt.json
```

- Import paths resolve **relative to the `.evt` file's directory**; each
  imported `.mox` is read from disk and compiled through the ordinary
  domain pipeline. A missing import file is a clean error naming the
  resolved path. An imported domain may itself declare `import schema` and
  `import rune` — the CLI provides that content too, so event fields
  target lowered JSON-Schema and Rune types like any other class.
- Diagnostics come from every file involved and render grouped per file,
  the way `.actor` compiles render them.
- `pherolang ir` on an `.evt` file emits only the event artifact; the domain
  IR is emitted by running `ir` on the `.mox` files themselves.
- `pherolang fmt` formats `.evt` files with the canonical layout: imports
  hoisted into a tight first section, then declarations grouped by kind
  (event → channel → subscription, source order within a kind), fields as
  `name: Type;` one per line, event bodies reordered to fields →
  governance → `cloudEvents` with canonical `;` on every statement line,
  `publishes` entries with a canonical trailing `;`, a channel's
  `of <scope>` clause on the header line, and a subscription body of the
  `events [ A B ]` line, the `consumer C` line carrying an optional
  `scope S` tail, the `when (...)` filter (interior verbatim), and the
  `delivery { ... }` block with one `word value;` entry per line in
  canonical order. Stdin is treated as `.mox`.
- Directory batch mode (`pherolang check <dir>`) picks `.evt` files up like
  every other surface: each contract in the directory compiles
  independently, imports resolved relative to it.
- `pherolang artifact check` classifies a non-empty event artifact by its
  `events`/`channels`/`subscriptions` keys (rule 5 of the classifier's
  precedence list). The **empty** event artifact serializes as exactly
  `{"formatVersion":2}` and therefore classifies as an ActorModel — a
  documented shape-sniffing limitation the empty IFML model shares (see
  the classification rules in the CLI's `artifact_check` module).

---

## Worked example

`tests/conformance/events/orders.evt`, the canonical fixture, contracts the
sample order flow over `tests/conformance/events/orders.mox`. The fence
below is the fixture verbatim, its import repointed so it compiles from
this document (the docs fences are compiled by CI):

```evt
import "../tests/conformance/events/orders.mox"

event OrderPlaced version "1.0.0" {
    orderId: String;
    total: int;
    status: OrderStatus;
    owner order_team;
    classification confidential;
    retention "7y";
    pii [ orderId ];
    cloudEvents {
        type "nz.example.orders.orderplaced.v1"
        source "/orders"
        subject "{orderId}"
    }
}

event OrderCancelled version "1.1.0" {
    orderId: String;
    reason: String;
}

channel orders of account {
    publishes OrderPlaced;
    publishes OrderCancelled;
}

subscription billing {
    events [ OrderPlaced OrderCancelled ]
    consumer billing_service scope account
    when (orderId != "")
    delivery {
        mode at_least_once;
        maxAttempts 5;
        backoffSeconds 10;
        timeoutSeconds 30;
        deadLetter orders;
    }
}

subscription analytics {
    events [ OrderPlaced ]
    consumer analytics_service
    when (total > 0)
}
```

Notes on the example: `status: OrderStatus` resolves to the enum the
imported domain declares (see the golden excerpt above — it serializes as a
qualified enum reference into `nz.example.orders`); `billing` and
`analytics` subscribe to overlapping event sets, each with exactly one
consumer; the `orders` channel and the `billing` subscription carry an
`account` scope (a topic-family dimension, carried verbatim — the
`analytics` subscription shows the scope-less shape); nothing in the file
names a transport. The `billing` filter can reference `orderId` because
*both* subscribed events carry it; the `analytics` filter may use `total`
because it lists only `OrderPlaced` — the same filter on `billing` would
be rule 13's routing error. `deadLetter orders` points at the declared
channel.

A filter comparing a string literal against a `String`-typed payload field
still type-checks — strings support equality — and warns under the
expression guard lint (rule L3 of `docs/EXPRESSIONS.md`; one warning per
filter, deduped across the per-event universes), suggesting the field be
declared as an enum so the compared literals are checked. The empty string
is excepted: `orderId != ""` here is an emptiness check (a sentinel can
never be a declared member), so it stays silent.

---

## Delivery model & governance (slice 2)

Slice 2 adds the delivery model as **declarations the artifact carries for
consumers** — never behaviors the driver executes. The issue-#31 scoping
decisions, recorded here as the contract:

- **CloudEvents attribute declarations override derived mappings.** An
  event's `cloudEvents { type ... source ... subject ... }` block is the
  integration seam with the downstream generator: when present, its
  values are authoritative for the generated CloudEvents envelope — the
  generator does not derive `type` from the event name or `source` from
  the package. Absent, the generator's own derivation applies. The driver
  validates only non-emptiness (rule 8); the CE spec's URI-reference /
  reverse-DNS shape checks are the generator's concern.
- **Webhook targets are runtime/tenant data — deliberately NOT modeled.**
  A subscription says *which consumer* receives *which events* under
  *what policy*; *where* that consumer is reachable (URLs, queue ARNs,
  connection strings) is deployment/tenant state that changes
  independently of the contract. Modeling it would couple the
  transport-independent DSL to a specific delivery topology. The
  `.deploy` surface is where environment binding belongs.
- **Versioning is a compatibility contract; transports are placement.**
  An event's `version` is a strict `MAJOR.MINOR.PATCH` that `pherolang
  artifact check --against` holds to the EVC rules (below), and a
  `.deploy` profile binds each channel to a transport of its target
  ([DEPLOY.md](DEPLOY.md#transport-bindings), pherolang#462). The
  contract itself still names no broker, wire encoding, or registry:
  CloudEvents envelopes, AsyncAPI, schema-registry publication,
  dead-letter machinery, and the transport adapters are downstream
  (codegraph, decision D1) — exactly the way the `.ddd` search
  projection leaves the engine to the backend.
- **Delivery policy + governance + filters are carried, not executed.**
  `at_most_once`/`at_least_once`/`effectively_once`, the tuning knobs,
  the dead-letter channel, the PII list, and the `when` filters are
  contract facts a consumer implements; Phero Lang's driver validates their
  *shape* (mode vocabulary, positive knobs, resolvable channel and field
  references, boolean filters) and stops there.

How the pieces compose on a subscription: `events [...]` selects the
routed event set, `when` narrows it per event (typed against every listed
event — rule 13), `delivery` states the reliability contract, and the
consumer binds it all to a transport endpoint that the artifact never
names.

---

## Integration events

A domain event is the aggregate's own fact; an integration event is the
shape published to consumers the producer never sees. `publish X as Y`
keeps them apart (pherolang#462): `X` stays **internal** — it may be
emitted by `.ddd` operations and evolve freely — and `Y` is what channels
publish and subscriptions name.

```evt
import "../tests/conformance/events/orders.mox"

event OrderRepriced version "1.0.0" {
    orderId: String;
    total: int;
    status: OrderStatus;
}

event OrderRepricedV1 version "1.0.0" {
    orderId: String;
    totalCents: int;
    open: boolean;
}

// The domain event stays internal; consumers see the integration event.
publish OrderRepriced as OrderRepricedV1 {
    totalCents = total * 100;
    open = status != OrderStatus.Cancelled;
}

channel orders {
    publishes OrderRepricedV1;
}
```

Every field of `Y` is bound once: explicitly by a phero-expr over `X`'s
payload, or implicitly by a same-named, same-typed field (`orderId`
above). The artifact records the completed binding list in `Y`'s field
order, so a producer serializes `Y` from an `X` without re-deriving
anything. The union integrity pass counts `Y` as emitted whenever an
operation emits `X` (`X0004`), and the semantic graph records a
`publishedFrom` edge from `Y` to `X`, so `graph query affected-by` on the
domain event reaches every consumer of its integration event.
`pherolang artifact check` re-checks the internal rule from the artifact
alone.

## Versions and compatibility

An event's `version` is its compatibility contract (pherolang#462). `pherolang
artifact check <new.json> --against <old.json>` classifies every event of
the new contract against the same-named event of the old one
(`phero_driver::event_compat`, the `.cmmn` CV discipline):

| Rule | Additive | Breaking |
|---|---|---|
| EVC1 events | a new event | a removed event (an internal one is additive — no consumer saw it) |
| EVC2 payload | a new field | a removed field; a changed field type |
| EVC3 publication | a new channel publishing the event | a channel that no longer publishes it |
| EVC6 internal events | any change to an event internal on both sides; an event that stops being internal | an event that turns internal |

Then the version rules apply: a breaking change under an unchanged major
version is an error (**EVC4**), and a breaking change where either side
lacks a `version` cannot be vouched for (**EVC5**). An additive change
needs no bump. The check exits `1` on an EVC4/EVC5 violation or a removed
published event; the report lines go to stdout, the refusals to stderr.

## Producer contract

The `.evt` layer declares what is published; the producing side lives on the
`.ddd` design (epic [#381](https://github.com/yestechgroup/pherolang/issues/381)).
A service operation's `emits` entry names the event, optionally the
transition arm that owns the fact (`emits PayRunApproved on Approve`), and
optionally the payload bindings that fill the event's fields
(`{ reversedTotal = self.total; }`). Compiled with the application's `.evt`
contracts, the design artifact resolves every entry to its contract and
records a complete, typed payload — one binding per declared field — so a
model-driven producer serializes exactly the declared shape. Every field is
required: a design that cannot fill one fails to compile (`E0413`).

Each emitting operation also carries the fixed save/outbox block: events are
written to an outbox in the save's transaction, published after commit, and
delivered at least once. This complements the subscription-side `delivery`
policy above: the producer guarantees at-least-once publication of committed
facts, and the subscription governs retries and dead-lettering on the
consuming side. The normative text, codes, and wire shape are in
[`docs/DDD.md`](DDD.md#executable-emissions-the-producer-contract).

## Conformance

`tests/conformance/events/` holds the canonical fixture set: `orders.mox`
(the domain), `orders.evt` (the contract, formatter-canonical), and
`orders.evt.json` (the committed artifact). The driver golden test
(`crates/phero-driver/tests/evt_golden.rs`) byte-compares the compiled
artifact, round-trips it through `from_json`, and pins the negative
diagnostics; the wire shape is pinned by
`crates/phero-ir/tests/event_model.rs`; the formatter golden
`tests/conformance/fmt/events.fmt.evt` is byte-compared by
`crates/phero-syntax/tests/fmt.rs`, and the CI fmt gate covers
`tests/conformance/events/`. Regenerate goldens with
`PHERO_UPDATE_FIXTURES=1 cargo test --workspace`.

The `examples/` side ships `support.evt` and `ecommerce.evt` (the latter
with a vocabulary-typed payload field), compiled and byte-pinned against
`examples/artifacts/` by `crates/phero-driver/tests/examples_artifacts.rs`.

---

## Cases as producers and consumers

A `.cmmn` case participates in the event plane directly (CM4, issue
[#428](https://github.com/yestechgroup/pherolang/issues/428)): a milestone
or the case outcome `emits` events of an imported contract — resolved with
the EV1 identity and published under the same EV3 outbox contract as an
operation's emissions — and a bare `.evt` on-part is the case's declared
subscription, which the union pass checks against the contracts' channels
(`X0018`). See [CMMN.md](CMMN.md#domain-lifecycle-and-events).

