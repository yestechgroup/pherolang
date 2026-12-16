//! Shared AST node types: names, type references, multiplicities,
//! modifiers, the actors family (inlined in `.mox` and standalone `.actor`
//! files alike), and the import declarations every surface reuses.

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    /// The identifier text. For escaped keywords the leading `^` is stripped.
    pub text: String,
    /// Span of the identifier as written, including the leading `^` for escaped keywords.
    pub span: Span,
    /// Whether the identifier was escaped with a leading `^`.
    pub escaped: bool,
}

/// A dot-separated qualified name, e.g. `nz.example.library.Book`.
#[derive(Debug, Clone, PartialEq)]
pub struct QualifiedName {
    /// At least one segment.
    pub segments: Vec<Name>,
    /// Span covering all segments and separators.
    pub span: Span,
}

impl QualifiedName {
    /// The qualified name joined with `.`, e.g. `nz.example.library.Book`.
    pub fn full_name(&self) -> String {
        self.segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect::<Vec<_>>()
            .join(".")
    }
}

/// A type reference: a qualified name used where a type is expected.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeRef {
    /// The referenced type name.
    pub name: QualifiedName,
    /// Span of the reference.
    pub span: Span,
}

/// Upper bound of a multiplicity range.
#[derive(Debug, Clone, PartialEq)]
pub enum MultBound {
    /// A numeric upper bound, e.g. the `5` in `[3..5]`.
    Int(i64),
    /// An unbounded upper bound, e.g. the `*` in `[1..*]`.
    Star,
}

/// Shape of a multiplicity annotation.
#[derive(Debug, Clone, PartialEq)]
pub enum MultiplicityKind {
    /// `[]` - unbounded collection (0..*).
    Unbounded,
    /// `[n]` - exactly `n` elements.
    Exact(i64),
    /// `[a..b]` or `[a..*]`.
    Range(i64, MultBound),
}

/// A multiplicity annotation such as `[]`, `[2]`, `[0..1]`, `[1..*]` or `[3..5]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Multiplicity {
    /// The parsed shape of the annotation.
    pub kind: MultiplicityKind,
    /// Span including the brackets.
    pub span: Span,
}

/// A target binding entry, e.g. `rust "chrono::NaiveDate"`.
#[derive(Debug, Clone, PartialEq)]
pub struct BindingEntry {
    /// Target key (a target name such as `rust`, `csharp` or `java`).
    pub key: Name,
    /// Bound value (the unescaped string literal text).
    pub value: String,
    /// Span covering the whole entry.
    pub span: Span,
}

/// A target-tagged body block: `<target> { ... }`, used as an operation body
/// and inside datatype `create`/`convert` blocks.
///
/// The block's contents are deliberately not parsed; the body text is the
/// source text strictly inside [`TargetBody::span`] (the braces), captured
/// verbatim (spacing, newlines, comments, and non-grammar characters intact)
/// by whoever holds the source text.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetBody {
    /// The target name, e.g. `rust`.
    pub target: Name,
    /// Span of the balanced `{ ... }` block, braces inclusive.
    pub span: Span,
}

/// The target of a `wraps` clause on a datatype.
#[derive(Debug, Clone, PartialEq)]
pub enum Wraps {
    /// The `opaque` keyword.
    Opaque(Span),
    /// A qualified foreign type name.
    Named(QualifiedName),
}

/// A default value assigned to an attribute with `=`.
#[derive(Debug, Clone, PartialEq)]
pub enum DefaultValue {
    /// A string literal (unescaped).
    Str { value: String, span: Span },
    /// An integer literal.
    Int { value: i64, span: Span },
    /// `true` or `false`.
    Bool { value: bool, span: Span },
    /// A (possibly qualified-by-context) identifier.
    Name(Name),
}

/// A single operation parameter: `type name`.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// The parameter type.
    pub type_ref: TypeRef,
    /// The parameter name.
    pub name: Name,
    /// Span covering the whole parameter.
    pub span: Span,
}

/// A single constraint entry of a feature's constraint block, e.g.
/// `pattern "[A-Z]{3}-[0-9]{4}"` or the value-less `set`.
#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    /// The constraint keyword, e.g. `pattern`. Only the constraint keywords
    /// are accepted (`pattern`, `minLength`, `maxLength`, `minimum`,
    /// `maximum`, and the value-less `unique` and `set`); other identifiers do
    /// not enter the block. `set` is contextual: an ordinary identifier
    /// everywhere else, and escapable as `^set`.
    pub name: Name,
    /// The constraint value.
    pub value: ConstraintValue,
    /// Span covering the whole entry.
    pub span: Span,
}

/// The value of a [`Constraint`] entry: a string (`pattern`), an integer
/// (length and numeric bounds), or a value-less collection marker (`unique`,
/// `set`).
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintValue {
    /// A string literal (unescaped).
    Str {
        /// The unescaped string value.
        value: String,
        /// Span of the literal.
        span: Span,
    },
    /// An integer literal.
    Int {
        /// The integer value.
        value: i64,
        /// Span of the literal.
        span: Span,
    },
    /// No value: `unique` and `set` are bare flags.
    Flag {
        /// Span of the whole entry.
        span: Span,
    },
}
/// An `actors { ... }` declaration: an actor/authorization model in the
/// Cedar spirit. Actors, capabilities, purposes, grants, delegations and
/// `never_both` exclusivity constraints are collected in source order into
/// separate lists.
#[derive(Debug, Clone, PartialEq)]
pub struct ActorsDecl {
    /// The actors-block name.
    pub name: Name,
    /// Declared actors, in source order.
    pub actors: Vec<ActorDecl>,
    /// Declared capabilities, in source order.
    pub capabilities: Vec<CapabilityDecl>,
    /// Declared purposes, in source order.
    pub purposes: Vec<PurposeDecl>,
    /// Declared obligations, in source order.
    pub obligations: Vec<ObligationDecl>,
    /// Declared grants, in source order.
    pub grants: Vec<GrantDecl>,
    /// Declared delegations, in source order.
    pub delegations: Vec<DelegationDecl>,
    /// Declared `never_both` exclusivity constraints, in source order.
    pub never_both: Vec<NeverBothDecl>,
    /// Declared `tenant <type_ref>` lines, in source order (pherolang#501).
    /// At most one is valid — a second is a driver error, so the AST keeps
    /// every one it parsed.
    pub tenants: Vec<TenantDecl>,
    /// Span of the whole declaration.
    pub span: Span,
}

/// A `tenant <type_ref>` member of an [`ActorsDecl`] (pherolang#501): the
/// class whose instances own the block's resources. A data-backed
/// delegation's `grantor` is matched against the resource's reference to
/// this class.
#[derive(Debug, Clone, PartialEq)]
pub struct TenantDecl {
    /// The tenant class.
    pub class: TypeRef,
    /// Span of the whole tenant declaration.
    pub span: Span,
}

/// Whether an [`ActorDecl`] was introduced by `actor` (a human principal) or
/// `agent` (an autonomous LLM agent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActorKind {
    /// `actor <name>` — a human actor.
    #[default]
    Human,
    /// `agent <name>` — an LLM agent.
    Agent,
}

/// A single `actor <name> ("extends" <name>)?` or `agent <name>
/// ("extends" <name>)?` member of an [`ActorsDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct ActorDecl {
    /// The actor name.
    pub name: Name,
    /// Whether this is a human `actor` or an `agent`.
    pub kind: ActorKind,
    /// The direct parent actor from the `extends` clause, if any.
    pub extends: Option<Name>,
    /// The `member of <type_ref>` clause (pherolang#501), if any: the class
    /// whose instance a session of this actor acts for — its grantee
    /// identity in a data-backed delegation.
    pub member_of: Option<TypeRef>,
    /// Span of the whole actor declaration.
    pub span: Span,
}

/// A single `capability <name> on <type_ref> ({ scope <Scope> })?` member
/// of an [`ActorsDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityDecl {
    /// The capability name.
    pub name: Name,
    /// The type the capability is granted on.
    pub class: TypeRef,
    /// The authored `{ scope <Scope> }` word (pherolang#371), when written:
    /// `CollectionVisibility`, `Restore`, or `Purge`; the driver validates
    /// it. `None` is an ordinary per-record action.
    pub scope: Option<Name>,
    /// Span of the whole capability declaration.
    pub span: Span,
}

/// A `purpose <name>` member of an [`ActorsDecl`]: a named purpose of the
/// authorization model, usable as a grouping/authorization dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct PurposeDecl {
    /// The purpose name.
    pub name: Name,
    /// Span of the whole purpose declaration.
    pub span: Span,
}

/// An `obligation <name>` member of an [`ActorsDecl`]: a named follow-through
/// action grant and delegation entries may attach — a declared vocabulary
/// the entries' obligation references resolve against.
#[derive(Debug, Clone, PartialEq)]
pub struct ObligationDecl {
    /// The obligation name.
    pub name: Name,
    /// Span of the whole obligation declaration.
    pub span: Span,
}

/// A `grant <actor> { ... }` block: the entries granted to one actor.
#[derive(Debug, Clone, PartialEq)]
pub struct GrantDecl {
    /// The actor the entries are granted to.
    pub actor: Name,
    /// Grant entries in source order. Empty bodies are allowed.
    pub entries: Vec<GrantEntryDecl>,
    /// Span of the whole grant declaration.
    pub span: Span,
}

/// One entry of a [`GrantDecl`]: a `permit`/`forbid` effect or a raw `cedar`
/// policy body.
#[derive(Debug, Clone, PartialEq)]
pub enum GrantEntryDecl {
    /// `("permit" | "forbid") <capability> ("when" (...))? obligation*`
    Effect(GrantEffectDecl),
    /// `cedar { ... }` — the raw body is captured verbatim (braces
    /// inclusive), exactly like an operation's target body.
    Cedar(TargetBody),
}

/// The effect of a [`GrantEffectDecl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// `permit` — the capability is allowed.
    Permit,
    /// `forbid` — the capability is denied.
    Forbid,
}

/// The session-kind modifier of a [`GrantEffectDecl`]: `human` restricts the
/// entry to human sessions, `agent` to automation (LLM-agent) sessions.
/// `human` is a contextual word (an ordinary identifier outside the
/// modifier position); `agent` is the real lexer keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKindModifier {
    /// `human` — human sessions only.
    Human,
    /// `agent` — automation sessions only.
    Agent,
}

/// A `permit`/`forbid` entry of a [`GrantDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct GrantEffectDecl {
    /// Whether the capability is permitted or forbidden.
    pub effect: Effect,
    /// The session-kind modifier, when the entry carries one (`permit human
    /// X` / `forbid agent X`). `None` — the default — applies to any
    /// session kind.
    pub session_kind: Option<SessionKindModifier>,
    /// The capability the effect applies to.
    pub capability: Name,
    /// Span of the raw `(...)` condition, parens inclusive. The condition
    /// text is the source strictly inside this span (same convention as
    /// [`TargetBody`]); its contents are not parsed.
    pub when: Option<Span>,
    /// Obligation names attached to the effect, in source order.
    pub obligations: Vec<Name>,
    /// Span of the whole effect entry.
    pub span: Span,
}

/// A `delegation <name> { from <actor> to <actor> ... }` member of an
/// [`ActorsDecl`]: effect entries delegated from one actor to another. The
/// entries reuse [`GrantEffectDecl`], but `cedar { ... }` entries are a
/// syntax error inside a delegation and never appear here.
#[derive(Debug, Clone, PartialEq)]
pub struct DelegationDecl {
    /// The delegation name.
    pub name: Name,
    /// The delegating actor (the required `from` line).
    pub from: Name,
    /// The receiving actor (the required `to` line).
    pub to: Name,
    /// The optional `purpose` line (the required order is `from` → `to` →
    /// `purpose` → entries).
    pub purpose: Option<Name>,
    /// The optional `via` clause (pherolang#501): the modeled grant record
    /// the delegation is backed by.
    pub via: Option<DelegationViaDecl>,
    /// Delegated effect entries in source order. Zero entries is legal.
    pub entries: Vec<GrantEffectDecl>,
    /// Span of the whole delegation declaration.
    pub span: Span,
}

/// The `via <type_ref> grantee <name> grantor <name> ("while" (...))?
/// ("scope" <name>)?` clause of a [`DelegationDecl`] (pherolang#501): the
/// delegated permits hold only while a record of the `via` class binds the
/// acting principal's membership (`grantee`) to the resource's tenant
/// (`grantor`), satisfies the `while` condition, and admits the capability
/// through its `scope` set.
#[derive(Debug, Clone, PartialEq)]
pub struct DelegationViaDecl {
    /// The grant-record class.
    pub class: TypeRef,
    /// The grant-record feature naming the grantee (matched to the acting
    /// principal's `member of` instance).
    pub grantee: Name,
    /// The grant-record feature naming the grantor (matched to the
    /// resource's tenant).
    pub grantor: Name,
    /// Span of the raw `(...)` `while` condition, parens inclusive (the
    /// [`GrantEffectDecl::when`] convention).
    pub while_: Option<Span>,
    /// The grant-record feature holding the admitted capability names.
    pub scope: Option<Name>,
    /// Span of the whole clause.
    pub span: Span,
}

/// A `never_both { <name>, <name> (, ...)? }` exclusivity constraint of an
/// [`ActorsDecl`]. Fewer than two names is a syntax error.
#[derive(Debug, Clone, PartialEq)]
pub struct NeverBothDecl {
    /// The mutually exclusive capability names (at least two).
    pub capabilities: Vec<Name>,
    /// Span of the whole constraint.
    pub span: Span,
}
/// One `import "<path>" (as <alias>)?` declaration shared by every
/// surface: a dependency on another source, resolved by the driver.
/// `alias` is `Some` only for the surfaces whose grammar has an `as`
/// clause (`.uc`/`.cmmn`); the alias-less surfaces (`.actor`, `.ddd`,
/// `.evt`, `.deploy`, `.dmn`) set `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    /// The imported path (the unescaped string literal payload).
    pub path: String,
    /// The alias from the `as` clause, when the surface has one.
    pub alias: Option<String>,
    /// Span of the whole declaration, `import` keyword included.
    pub span: Span,
}

/// Which import kind an [`ImportSchemaDecl`] declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportKind {
    /// `import schema "<path>" (as <name>)?`: a JSON Schema type imported
    /// into the package's namespace.
    Schema,
    /// `import rune "<path>"`: a Rune DSL (`.rosetta`) namespace set
    /// imported into the package's namespace. A whole namespace set is
    /// imported, not one type, so the declaration takes no `as` alias.
    /// The pre-RN13 `import sigil` spelling parses to this kind too.
    Rune,
}

/// An `import schema "<path>" (as <name>)?` or `import rune "<path>"`
/// declaration of a `.mox` file, discriminated by [`ImportSchemaDecl::kind`]:
/// a JSON Schema type or a Rune DSL (`.rosetta`) namespace set imported into
/// the package's namespace. The `schema`/`sigil` words are contextual
/// keywords (only special directly after `import`), so existing models may
/// keep using either as an identifier. The driver derives an imported
/// schema's name from the `as` clause, or from the path's file stem when the
/// clause is absent; a sigil import never takes an alias (an `as` clause is
/// a syntax error).
#[derive(Debug, Clone, PartialEq)]
pub struct ImportSchemaDecl {
    /// Which import kind this declaration is.
    pub kind: ImportKind,
    /// The imported path (the unescaped string literal payload), resolved
    /// relative to the declaring `.mox` file's directory.
    pub path: String,
    /// The name the import joins the package namespace as, from the `as`
    /// clause. `None` when the import relies on the path's file stem
    /// (always `None` for a sigil import).
    pub alias: Option<Name>,
    /// Span of the whole declaration, `import` keyword included.
    pub span: Span,
}

/// The root node of a parsed `.actor` source: `import` declarations
/// followed by `actors` blocks. The block grammar is identical to the
/// inline [`ActorsDecl`] of `.mox` sources. An `import` after an actors
/// block is a syntax error; an empty import or block list is legal, and so
/// are duplicate imports — those are semantic questions for the driver.
#[derive(Debug, Clone, PartialEq)]
pub struct ActorFile {
    /// The `import` declarations in source order.
    pub imports: Vec<Import>,
    /// The `actors` blocks in source order.
    pub blocks: Vec<ActorsDecl>,
}
/// A contextual feature modifier: the `id` or `readonly` keyword written
/// before a feature's type. The lexer emits both as ordinary identifiers;
/// they act as modifiers only in modifier position (before the feature).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModifierKind {
    /// `id` — the feature is part of the class identity.
    Id,
    /// `readonly` — the feature cannot be reassigned after initialization.
    ReadOnly,
}

impl ModifierKind {
    /// The keyword text as written in the source.
    pub fn keyword(self) -> &'static str {
        match self {
            ModifierKind::Id => "id",
            ModifierKind::ReadOnly => "readonly",
        }
    }
}

/// The `id`/`readonly` modifiers of a feature, each carrying the span of the
/// modifier keyword as written. Escaped forms (`^id`, `^readonly`) are never
/// modifiers. Repeating a modifier is idempotent (the first occurrence wins).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// Span of the `id` modifier keyword, if present.
    pub id: Option<Span>,
    /// Span of the `readonly` modifier keyword, if present.
    pub read_only: Option<Span>,
}

impl Modifiers {
    /// Records one modifier; repeats are idempotent (the first span wins).
    pub fn push(&mut self, kind: ModifierKind, span: Span) {
        match kind {
            ModifierKind::Id => self.id = self.id.or(Some(span)),
            ModifierKind::ReadOnly => self.read_only = self.read_only.or(Some(span)),
        }
    }

    /// `true` when neither modifier is present.
    pub fn is_empty(&self) -> bool {
        self.id.is_none() && self.read_only.is_none()
    }

    /// `true` when the feature carries the `id` modifier.
    pub fn is_id(&self) -> bool {
        self.id.is_some()
    }

    /// `true` when the feature carries the `readonly` modifier.
    pub fn is_read_only(&self) -> bool {
        self.read_only.is_some()
    }
}
