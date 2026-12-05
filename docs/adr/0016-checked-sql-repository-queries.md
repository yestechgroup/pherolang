# ADR 0016: Repository read models are checked PostgreSQL, not a Phero query language

* Issue: [#505](https://github.com/yestechgroup/pherolang/issues/505) (SQL typed against the domain)
* Status: accepted
* Follow-up: [#506](https://github.com/yestechgroup/pherolang/issues/506) (a shared storage contract)
* Related: [docs/DDD.md](../DDD.md#checked-sql-repository-queries-dd10) (DD10), DD9 typed repository queries

## Context

CrewBase needs historical reads per worker (employment terms, pay rates,
hours, leave) to calculate leave and minimum pay. DD9 queries select one
aggregate by a typed predicate, with no joins and no aggregation. That is the
right limit for an aggregate finder, but these reads span aggregates and
depend on effective dates.

There were two ways to extend this: grow DD9 into a temporal, joining query
language, or let the operation's implementation be SQL. The physical
PostgreSQL schema comes from the Phero model, so SQL can be checked rather
than left as free text, but only partly from inside pherolang: the
class-to-table mapping (naming, value-object child tables, tenant columns,
type mapping) lives in codegraph.

## Decision

1. **A repository operation may be implemented by an external `.sql` file:**
   `Dto[] name(params) sql "<path>" capability …;`. The design keeps the
   contract (name, typed parameters, DTO return, multiplicity,
   capabilities), and SQL is the query. DD9 stays the aggregate finder.
2. **PostgreSQL only, stated explicitly.** The artifact carries
   `dialect: "postgresql"`. Portability is not promised.
3. **pherolang checks what it can decide without a schema:** one statement,
   read-only (including no data-modifying CTE, no row locks, and no
   session-altering functions, so the query cannot get around RLS), named
   placeholders that name scalar parameters, a DTO return type, and an
   explicit projection that binds the DTO members by name (E0420–E0427).
4. **The schema owner checks the rest.** codegraph validates tables,
   columns, types and nullability against the schema it generates, and the
   generated application checks again against a live database
   (cornucopia).
5. **The SQL text is embedded in the artifact** (`sql.source`), so the
   artifact stays self-contained. `DDD_MODEL_FORMAT_VERSION` goes to 4,
   because an older reader would otherwise silently drop the
   implementation.
6. **The SQL engine is `polyglot-sql`, pinned exactly** (`=0.14.4`, only the
   PostgreSQL dialect plus the semantic features), behind `phero-driver`'s
   default-on `sql` feature. It is pure Rust and builds for
   `wasm32-unknown-unknown`, but it adds about 950 KB brotli to the Studio
   worker: measured at 2,295,493 bytes against ADR 0015's 1,572,864 budget.
   So `phero-lsp-wasm`, which already builds the driver without default
   features, leaves it off (1,341,892 bytes, unchanged). The CLI and the
   native LSP run every check. In the Studio, a SQL query gets only the
   checks that need no engine: the file is provided (E0420) and the return
   is a DTO (E0425). Unlike sqlparser-rs, polyglot-sql also has
   schema-aware validation (`validate_with_schema`) and projection analysis
   with types and nullability (`analyze_query`), which #506 and codegraph
   will use. All calls go through one adapter module
   (`phero-driver/src/ddd/sql_queries.rs`).

## Consequences

- CrewBase-style read models are written in SQL that developers already
  know, and they keep Phero's contract, capability and tenant guarantees.
- The Studio demo does not analyse SQL text. Bringing it back means raising
  ADR 0015's budget, or loading the engine as a separate, lazily fetched
  module.
- Until #506 lands, the editor does not catch a misspelled column. Generation
  catches it, and the build catches it again. That gap is a known cost.
- `polyglot-sql` is young and has a single maintainer. The exact pin and the
  single adapter keep a swap to sqlparser-rs cheap: we would lose only
  projection analysis, which a small projection walk can replace.
- A `.sql` file is a companion input like a machine reference. Every host
  (CLI, LSP, Studio) supplies it through the existing `MachineSources`
  channel. No new host API.
