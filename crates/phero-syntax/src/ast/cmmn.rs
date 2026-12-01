//! The `.cmmn` case-management DSL AST.

use super::*;

// --- .cmmn case management ---------------------------------------------------

/// A `.cmmn` file: `import` declarations followed by `case` declarations
/// (imports must come first).
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnFile {
    /// The `import` declarations in source order.
    pub imports: Vec<Import>,
    /// Declared cases, in source order.
    pub cases: Vec<CmmnCase>,
}

/// A `case <name> { ... }` declaration: one case definition — its roles,
/// typed case file, and plan items. The interleaved source order of the
/// member kinds is not preserved; each kind is collected into its own
/// source-ordered list.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnCase {
    /// The case name.
    pub name: String,
    /// Span of the declared case name itself (the navigation index's
    /// definition site).
    pub name_span: Span,
    /// Description from the doc comment directly above the declaration
    /// (contiguous `///` lines, joined).
    pub description: Option<String>,
    /// Declared roles in source order.
    pub roles: Vec<CmmnRole>,
    /// Declared case-file items in source order.
    pub case_file: Vec<CmmnFileItem>,
    /// Declared top-level plan items in source order (stages nest their
    /// children).
    pub plan_items: Vec<CmmnItemDecl>,
    /// The `version "X.Y.Z";` metadata (CM7, issue pherolang#431), as
    /// written, with the span of the whole member — the compatibility
    /// contract running case instances pin against.
    pub version: Option<(String, Span)>,
    /// The case-level `requires: <Capability>;` clause (CM3): who may start
    /// the case — the capability name and the span of the name.
    pub requires: Option<(String, Span)>,
    /// The case-level `emits <Event>, ...;` clause (CM4): the events the
    /// case's outcome publishes when it completes.
    pub emits: Vec<Name>,
    /// The `start on <item>.<trigger>;` member (pherolang#463): the
    /// case-file event that starts a case instance.
    pub start: Option<CmmnStart>,
    /// Span of the whole declaration.
    pub span: Span,
}

/// A `start on <item>.<trigger>;` case member (pherolang#463): the
/// aggregate event — `create`, a machine trigger, or an emitted domain
/// event of a by-identity case-file item — that starts a case instance.
/// The driver validates the on-part; the grammar is the criterion on-part.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnStart {
    /// The watched on-part, as written.
    pub on_part: CmmnOnPart,
    /// Span of the whole member, `;` included.
    pub span: Span,
}

/// A `role <name> (as <actor>)?;` declaration: a named case role,
/// optionally bound to an `.actor` surface actor.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnRole {
    /// The role name.
    pub name: String,
    /// Span of the declared role name itself.
    pub name_span: Span,
    /// The bound actor name from the `as` clause, when present.
    pub actor: Option<String>,
    /// Span of the `as` actor mention as written, when present.
    pub actor_span: Option<Span>,
    /// Span of the whole declaration.
    pub span: Span,
}

/// A case-file item declaration: `Type[mult]? name;` (the `.mox` attribute
/// production, type-first).
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnFileItem {
    /// The item name.
    pub name: String,
    /// Span of the declared item name itself.
    pub name_span: Span,
    /// The item's type reference.
    pub type_ref: TypeRef,
    /// The multiplicity annotation, when present.
    pub multiplicity: Option<Multiplicity>,
    /// Description from the doc comment directly above the declaration.
    pub description: Option<String>,
    /// Span of the whole declaration.
    pub span: Span,
}

/// A plan item declaration: a `task`, `service`, `decision`, `milestone`,
/// `timer`, or `stage` (optionally prefixed `discretionary` for tasks, services,
/// and decisions), with its body members folded into per-kind fields.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnItemDecl {
    /// The plan item name.
    pub name: String,
    /// Span of the declared plan item name itself.
    pub name_span: Span,
    /// Description from the doc comment directly above the declaration.
    pub description: Option<String>,
    /// `true` when declared with the `discretionary` prefix.
    pub discretionary: bool,
    /// The structural kind.
    pub kind: CmmnItemKind,
    /// The `performer: <role>;` clause, wherever it was declared — the
    /// driver validates that only a human task carries one.
    pub performer: Option<(String, Span)>,
    /// Span of the `performer` role name itself (the clause span is
    /// [`CmmnItemDecl::performer`]'s second half), when the clause was
    /// declared.
    pub performer_span: Option<Span>,
    /// The `requires: <Capability>;` clause (CM3, issue pherolang#427): the
    /// capability name and the span of the name itself. The driver validates
    /// that only a human task or a discretionary item carries one.
    pub requires: Option<(String, Span)>,
    /// The `emits <Event>, ...;` clause (CM4, issue pherolang#428): the
    /// events reaching the item publishes, as written. The driver validates
    /// that only a milestone carries one.
    pub emits: Vec<Name>,
    /// The `execute <alias>.<Service>.<operation>;` clause, wherever it
    /// was declared — the driver validates that only a service task
    /// carries one.
    pub execute: Option<CmmnExecute>,
    /// The `invokes <qualified-name>;` clause, wherever it was declared —
    /// the driver validates that only a decision task carries one.
    pub invokes: Option<CmmnInvoke>,
    /// The `inputs { <name>* }` lists of a decision body, merged in source
    /// order (the `.dmn` service-list rule: repeated blocks extend).
    pub inputs: Vec<Name>,
    /// The `<parameter> = <item>(.<feature>)*` entries of the `inputs`
    /// lists (pherolang#467): explicit parameter bindings of a service
    /// task, in source order. The bare entries stay in
    /// [`CmmnItemDecl::inputs`].
    pub input_bindings: Vec<CmmnInputBinding>,
    /// The `outputs { <name>* }` lists of a decision body, merged in
    /// source order.
    pub outputs: Vec<Name>,
    /// `entry` criteria in source order.
    pub entry: Vec<CmmnCriterion>,
    /// `exit` criteria in source order.
    pub exit: Vec<CmmnCriterion>,
    /// The `required;` control flag.
    pub required: bool,
    /// The `auto;` control flag (auto-start).
    pub auto: bool,
    /// The `repeats;` control flag.
    pub repeats: bool,
    /// The `after "<ISO-8601 duration>";` clause of a timer body
    /// (pherolang#464), as written with the span of the clause — the driver
    /// validates that only a timer carries one.
    pub after: Option<(String, Span)>,
    /// The `repeat <n>;` clause of a timer body (pherolang#464), with the
    /// span of the clause.
    pub repeat: Option<(i64, Span)>,
    /// Span of the whole declaration.
    pub span: Span,
}

/// The structural kind of a [`CmmnItemDecl`], with its body payload.
#[derive(Debug, Clone, PartialEq)]
pub enum CmmnItemKind {
    /// A human task.
    Task,
    /// A service task invoking a `.ddd` service operation.
    Service,
    /// A decision task invoking a `.dmn` decision service.
    Decision,
    /// A milestone: a case goal reached when its entry criteria satisfy.
    Milestone,
    /// A timer event listener (pherolang#464): occurs once its `after`
    /// duration elapses while it is available.
    Timer,
    /// A stage grouping nested plan items.
    Stage {
        /// The nested plan items in source order.
        items: Vec<CmmnItemDecl>,
    },
}

/// An `execute <alias>.<Service>.<operation>;` clause of a service body.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnExecute {
    /// The import alias naming the dependency set.
    pub alias: String,
    /// The service's name.
    pub service: String,
    /// The operation's name.
    pub operation: String,
    /// Span of the `Service.operation` mention (the alias is a file-scope
    /// qualifier, not part of the resolved name).
    pub reference_span: Span,
    /// Span of the whole clause, `;` included.
    pub span: Span,
}

/// An `invokes <qualified-name> [version <pin>];` clause of a decision
/// body. Committed once `invokes` matched: a missing `;` is a reported
/// error. The qualified name lowers **as written** (joined segments); the
/// optional `version` pin (pherolang#154) lowers with it.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnInvoke {
    /// The invoked decision service's qualified name, **as written** — the
    /// driver resolves it by its last segment (the rule-17 convention) and
    /// the artifact lowers the authored spelling.
    pub service: String,
    /// Span of the invoked qualified name as written.
    pub name_span: Span,
    /// The `version compatible` / `version "<X.Y.Z>"` pin, when written
    /// (pherolang#154) — the same shape the `.ddd` decision references take.
    pub pin: Option<DddVersionPin>,
    /// Span of the whole clause, `;` included.
    pub span: Span,
}

/// One `<parameter> = <item>(.<feature>)*` entry of an `inputs` list
/// (pherolang#467): binds an executed operation's parameter to a case-file
/// item, or to a feature path inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnInputBinding {
    /// The bound parameter, as written.
    pub parameter: Name,
    /// The case-file item supplying it.
    pub item: Name,
    /// The feature path inside the item, in order (empty: the item itself).
    pub path: Vec<Name>,
    /// Span of the whole entry.
    pub span: Span,
}

/// An `entry`/`exit` criterion of a plan item body: the on-parts the
/// criterion reacts to and the optional `when (...)` if-part.
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnCriterion {
    /// The on-parts in source order.
    pub on_parts: Vec<CmmnOnPart>,
    /// The `when (...)` condition: the span strictly inside the parens
    /// (the `when`-condition convention; the driver slices the source).
    pub when: Option<Span>,
    /// Span of the whole criterion, `;` included.
    pub span: Span,
}

/// One on-part of a [`CmmnCriterion`]: `name` (a domain event) or
/// `name.tail` (a plan item standard event or case-file transition — the
/// driver validates the tail against its transition tables).
#[derive(Debug, Clone, PartialEq)]
pub struct CmmnOnPart {
    /// The watched element's name.
    pub source: String,
    /// Span of the watched element's name itself (the tail is excluded).
    pub source_span: Span,
    /// The tail word, when the reference is dotted.
    pub event: Option<String>,
    /// Span of the whole on-part.
    pub span: Span,
}
