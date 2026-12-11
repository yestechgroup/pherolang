//! Single source of truth for the `.ddd` design DSL's contextual keywords.
//!
//! Every `.ddd` contextual keyword is an ordinary identifier that is special
//! only in a particular grammar position, so two consumers must agree on the
//! same word list: the parser (which matches them positionally) and the
//! formatter (which recognizes them and re-emits some groups in a canonical
//! order). This module is the one table both consume:
//!
//! * [`STEREOTYPES`] — the stereotype keywords, in grammar order. The
//!   parser's `choice` alternatives are built from this table in order; the
//!   formatter's design dispatch recognizes `abstract` plus these words
//!   ([`starts_design_decl`]).
//! * [`DESIGN_FLAGS`] — the design flags, in **canonical order**: the parser
//!   accepts them in any source order, the formatter re-emits them in table
//!   order. [`DddFlagKind::keyword`] in [`crate::ast`] derives from this
//!   table too.
//! * [`REPOSITORY_BUILTINS`] — the built-in repository operations; the
//!   parser and the formatter recognize them through
//!   [`builtin_from_keyword`], and [`DddBuiltinOp::from_keyword`] and
//!   [`DddBuiltinOp::keyword`] derive from the same rows.
//! * [`SEARCH_MEMBERS`] — the search-body member kinds, in **canonical
//!   order**: the parser's member `choice` alternatives are built from this
//!   table in order, and the formatter sorts a search body into this order
//!   ([`search_member_rank`]) and dispatches its scans by
//!   [`search_member_kind`].
//!
//! The remaining single words ([`APPLICATION`], [`BASE`], [`MODULE`],
//! [`SERVICE`], [`SEARCH`], [`EXTEND`], [`ABSTRACT`], [`REPOSITORY`],
//! [`INJECT`], [`DECISION`], [`EMITS`], [`INVOKES`], [`EFFECTIVE`], [`REFUSE`],
//! [`TRANSITION`],
//! [`THROWS`], [`FROM`], [`BOOST`], [`ANALYZER`], [`LIMIT`], [`MAX`],
//! [`CURSOR`], [`WHERE`], [`SORT`], [`PAGE`], [`ASC`], [`DESC`]) are
//! matched on both sides at fixed grammar positions; they carry no canonical
//! order. [`FROM`] names an existing lexer keyword rather than a contextual
//! word (see its doc).
//! The `ranking` value words (`bm25`, `tfIdf`, `exact`, `custom`) are
//! parser-only — the formatter re-emits whatever follows the `ranking`
//! keyword — so they stay in the parser alone.
//!
//! Tests at the bottom pin every order against the spec (mirrored by
//! `docs/DDD.md`), so a deliberate table reorder fails a test instead of
//! silently changing canonical output.

use crate::ast::{DddBuiltinOp, DddFlagKind, DddStereotype};
use crate::lexer::Token;

/// The `application <name> { ... }` keyword.
pub(crate) const APPLICATION: &str = "application";
/// The `base <qualified-name>` keyword of the application body.
pub(crate) const BASE: &str = "base";
/// The `module <name> { ... }` keyword of the application body.
pub(crate) const MODULE: &str = "module";
/// The `service <name> { ... }` keyword of a module body.
pub(crate) const SERVICE: &str = "service";
/// The `search <name> { ... }` keyword of a module body.
pub(crate) const SEARCH: &str = "search";
/// The retired `extend <Class> { ... }` alias of [`CHILDREN`]
/// (issue pherolang#179; renamed by DD4, issue pherolang#301). A contextual
/// word like the rest — an ordinary identifier everywhere else (`^extend`
/// escapes). Removed from the grammar in 0.5 (DF4, issue pherolang#327):
/// the parser refuses it, and `pherolang fmt` rewrites it to `children` as
/// the mechanical migration path. This constant survives only for the
/// formatter's dispatch.
pub(crate) const EXTEND: &str = "extend";
/// The optional `abstract` modifier of a design declaration.
pub(crate) const ABSTRACT: &str = "abstract";
/// The `root` boundary clause of an entity design (DD4, issue
/// pherolang#301): an authored aggregate root.
pub(crate) const ROOT: &str = "root";
/// The `aggregate <Root>` boundary clause of an entity design (DD4): an
/// authored aggregate membership.
pub(crate) const AGGREGATE: &str = "aggregate";
/// The `invariant <raw_expr>;` clause of an entity or value design (DD5,
/// issue pherolang#302).
pub(crate) const INVARIANT: &str = "invariant";
/// The canonical `children <Class> { ... }` child-operation block keyword
/// (DD4, issue pherolang#301; formerly `extend`).
pub(crate) const CHILDREN: &str = "children";
/// The `case "<path>";` module member (CM1, issue pherolang#425): the
/// module **owns** the `.cmmn` cases of that file, compiled inside the
/// design with the application's own designs in scope (ADR 0014).
pub(crate) const CASE: &str = "case";
/// The `repository <name> { ... }` keyword of a design declaration.
pub(crate) const REPOSITORY: &str = "repository";
/// The `inject <name>;` keyword of a service body.
pub(crate) const INJECT: &str = "inject";
/// The `inject decision <qualified-name>;` discriminator word of a service
/// body: the second `inject` form, declaring a decision-service dependency
/// (the `.dmn` dimension — loosely coupled at the wire layer, validated by
/// the decisions entry point). A contextual word like the rest: special
/// only right after `inject`, an ordinary identifier everywhere else
/// (`^decision` escapes).
pub(crate) const DECISION: &str = "decision";
/// The `invokes <DecisionService> (, <DecisionService>)*` clause of a
/// service operation: the decision services the operation invokes (the
/// `.dmn` dimension — loosely coupled at the wire layer, validated by the
/// decisions entry point). A contextual word like the rest: special only
/// in the clause position between a service operation's `capability`
/// clause and its `emits` clause, an ordinary identifier everywhere else.
/// Repository operations take no `invokes` clause (the wire artifact's
/// repository operations carry none, so accepting one would silently drop
/// data).
pub(crate) const INVOKES: &str = "invokes";
/// The `compatible` word of a decision reference's `version` pin
/// (pherolang#154): `invokes RiskScore version compatible` and the exact
/// `version "1.4.2"` shape. A contextual word like the rest — special
/// only right after a reference's `version` discriminator, an ordinary
/// identifier everywhere else (`^compatible` escapes; a service may be
/// named `compatible`). `version` itself is the existing lexer keyword
/// token (the `.mox` vocabulary keyword), not a new one.
pub(crate) const COMPATIBLE: &str = "compatible";
/// The `effective <field>` selector of an `invokes` entry (pherolang#512):
/// the record's date feature that picks, per record, the latest provided
/// model version whose `effective` date is on or before it. A contextual
/// word — special only right after an `invokes` entry's name (and its
/// mapping block), an ordinary identifier everywhere else (`^effective`
/// escapes).
pub(crate) const EFFECTIVE: &str = "effective";
/// The `refuse when (<expr>)` clause of an `invokes` entry (pherolang#512):
/// the decided outputs, read together with the record, refuse the
/// operation before its save. A contextual word — special only at the end
/// of an `invokes` entry, followed by the `when` keyword token; an ordinary
/// identifier everywhere else (`^refuse` escapes).
pub(crate) const REFUSE: &str = "refuse";
/// The `emits <Event> (, <Event>)*` clause of a service operation: the
/// events the operation produces (loosely coupled to the `.evt` layer —
/// existence/coverage resolve in the union integrity pass, never at the
/// wire layer). A contextual word like the rest: special only in the
/// clause position between a service operation's `invokes` clause and its
/// `transition` binding, an ordinary identifier everywhere else.
/// Repository operations take no `emits` clause (the wire artifact's
/// repository operations carry none, so accepting one would silently drop
/// data).
pub(crate) const EMITS: &str = "emits";
/// The `throws <Error> (, <Error>)*` clause of a declared/delegated service
/// operation and a declared repository operation (DD7, issue
/// pherolang#304): the declared error vocabulary the operation can raise.
/// A contextual word like the rest — special only in the clause position
/// between a service operation's `transition` binding and its `when` guard
/// (repository operations: directly after the signature), an ordinary
/// identifier everywhere else (`^throws` escapes). The entries are bare
/// names; a built-in repository operation takes no clause.
pub(crate) const THROWS: &str = "throws";
/// The `transition <Trigger>` clause of a delegated service operation
/// (issue pherolang#176): the explicit transition binding — the machine-bound
/// transition the `=> <target>.<operation>` delegation fires. The
/// qualified spelling `transition <EnumType>.<Trigger>` names the machine
/// by its **enum type name** (pherolang machine declarations are field-named
/// — `machine status: PayRunStatus` — so a machine-name qualifier does not
/// exist as authored); multi-machine modules require it. A contextual word
/// like the rest: special only in the clause position between a service
/// operation's `emits` clause and its `when` guard, an ordinary identifier
/// everywhere else. The binding is legal only on a delegation to a
/// repository `save` — the driver validates the trigger against the
/// machine bound to the target's repository design.
pub(crate) const TRANSITION: &str = "transition";
/// The optional `protected` visibility modifier of a service or repository
/// operation (Sculptor's `protected` — the operation stays off the public
/// interface). A contextual word like the rest: in leading position it is
/// the modifier, anywhere else an ordinary name.
pub(crate) const PROTECTED: &str = "protected";
/// The `machine <field>: <Enum> { ... }` keyword of a design declaration.
pub(crate) const MACHINE: &str = "machine";
/// The `initial <State>;` member of a `machine` body.
pub(crate) const INITIAL: &str = "initial";
/// The `terminal <State>;` member of a `machine` body.
pub(crate) const TERMINAL: &str = "terminal";
/// The `via <Trigger>` clause of a machine transition.
pub(crate) const VIA: &str = "via";
/// The `lifecycle { ... }` block of an entity design (pherolang#371): the
/// persistence lifecycle — deletion strategy, marker, default visibility,
/// and propagation.
pub(crate) const LIFECYCLE: &str = "lifecycle";
/// The `deletion <Strategy>;` member of a `lifecycle` block.
pub(crate) const DELETION: &str = "deletion";
/// The `marker <Kind>(<field>[, <Literal>]);` member of a `lifecycle` block.
pub(crate) const MARKER: &str = "marker";
/// The `visibility <Default>;` member of a `lifecycle` block.
pub(crate) const VISIBILITY: &str = "visibility";
/// The `propagation <Rule>;` member of a `lifecycle` block.
pub(crate) const PROPAGATION: &str = "propagation";
/// The `boost <int>` keyword of a `text` field.
pub(crate) const BOOST: &str = "boost";
/// The `analyzer "<...>"` keyword, both as a search member and as a `text`
/// field clause.
pub(crate) const ANALYZER: &str = "analyzer";
/// The `limit <int>` member of a `pagination` block, reused by a repository
/// query's `page` clause (DD9): `page limit <int> max <int> cursor?`.
pub(crate) const LIMIT: &str = "limit";
/// The `max <int>` member of a `pagination` block, reused by a repository
/// query's `page` clause (DD9).
pub(crate) const MAX: &str = "max";
/// The `cursor` member of a `pagination` block, reused by a repository
/// query's `page` clause (DD9).
pub(crate) const CURSOR: &str = "cursor";
/// The `where (<raw predicate>)` clause of a repository query operation
/// (DD9): the read-only predicate, captured as a `raw_parens` span exactly
/// like the `when` guard (the parentheses are included and the expression
/// inside is deliberately unparsed). A contextual word like the rest —
/// special only in the query-clause position directly after a declared
/// repository operation's signature and `throws` clause, an ordinary
/// identifier everywhere else (`^where` escapes, and a repository operation
/// may be named `where`).
pub(crate) const WHERE: &str = "where";
/// The `sql "<path>"` clause of a repository query operation (DD10, checked
/// SQL queries, issue pherolang#505): the read-only query is an external
/// PostgreSQL `SELECT` file, resolved relative to the declaring `.ddd` file
/// and read by the host. It takes the place of the DD9 `where`/`sort`/`page`
/// clauses (ordering and paging belong to the SQL). A contextual word like
/// the rest — special only directly after a declared repository operation's
/// signature and `throws` clause when a string literal follows.
pub(crate) const SQL: &str = "sql";
/// The `sort <key> ("asc" | "desc")? (, <key> ...)*` clause of a repository
/// query operation (DD9): the ordered keys of the read-only projection,
/// written between the `where` predicate and the `page` window. The same
/// contextual word the search `sort` member uses — special only in the
/// clause position, an ordinary identifier everywhere else.
pub(crate) const SORT: &str = "sort";
/// The `page (limit <int>)? (max <int>)? cursor?` clause of a repository
/// query operation (DD9): the query's page window, written after `sort` and
/// before `capability`. A contextual word like the rest.
pub(crate) const PAGE: &str = "page";
/// The `asc` sort direction of a repository query's `sort` key (DD9). It is
/// the **default** direction: the parser records it, and the formatter omits
/// it in canonical output (`sort createdDate desc, id asc` formats to
/// `sort createdDate desc, id`). A contextual word like the rest.
pub(crate) const ASC: &str = "asc";
/// The `desc` sort direction of a repository query's `sort` key (DD9): the
/// non-default direction, re-emitted by the formatter. A contextual word like
/// the rest.
pub(crate) const DESC: &str = "desc";
/// The `from <source>` word of a DTO projection (issue pherolang#300):
/// `dto BookSummary from Book { ... }` names the designed class the
/// projection reads. Unlike the other words here, `from` is **already a
/// real lexer keyword** (the `.mox` import / `.actor` delegation word), so
/// this constant only names the token text the `.ddd` DTO grammar
/// recognizes — no new lexer keyword is introduced. It is special only in
/// the DTO-suffix position directly after a `dto` design's flags; anywhere
/// else it remains the ordinary keyword, and the escaped `^from` form is an
/// ordinary name even there.
pub(crate) const FROM: &str = "from";

// The executable statement-body words (issue pherolang#178). They are
// contextual like every `.ddd` word: `let`/`guard`/`if`/`return` lead a
// statement, `else` follows a `let` initializer or `guard` condition (or an
// `if` branch), `error` introduces a raise, and `self` is the primary
// repository receiver — everywhere else they are ordinary names.
/// The `let <name> = <expr>;` statement word.
pub(crate) const LET: &str = "let";
/// The `guard <expr> else error ...;` statement word.
pub(crate) const GUARD: &str = "guard";
/// The `else` word of a let-else, a guard, or an `if` branch.
pub(crate) const ELSE: &str = "else";
/// The `error <Variant>(<args>)` raise word.
pub(crate) const ERROR: &str = "error";
/// The `if <cond> { ... } else { ... }` statement word.
pub(crate) const IF: &str = "if";
/// The `return <expr>?;` statement word.
pub(crate) const RETURN: &str = "return";

/// The stereotype keywords, in grammar order: the parser's `choice`
/// alternatives are built from this table in order, and the canonical
/// order is the table order.
pub(crate) const STEREOTYPES: [(&str, DddStereotype); 3] = [
    ("entity", DddStereotype::Entity),
    ("value", DddStereotype::Value),
    ("dto", DddStereotype::Dto),
];

/// The design flags, in canonical order: the parser accepts them in any
/// source order; the formatter re-emits them in this order whatever the
/// source order (and `DddFlags`' field order in the AST mirrors the table).
pub(crate) const DESIGN_FLAGS: [(&str, DddFlagKind); 5] = [
    ("scaffold", DddFlagKind::Scaffold),
    ("auditable", DddFlagKind::Auditable),
    ("optimisticLocking", DddFlagKind::OptimisticLocking),
    ("nonPersistent", DddFlagKind::NonPersistent),
    ("cache", DddFlagKind::Cache),
];

/// The built-in repository operations, in table order (their recognition
/// is order-independent; the order pins the keyword list).
pub(crate) const REPOSITORY_BUILTINS: [(&str, DddBuiltinOp); 6] = [
    ("findById", DddBuiltinOp::FindById),
    ("findAll", DddBuiltinOp::FindAll),
    ("findByExample", DddBuiltinOp::FindByExample),
    ("findByKeys", DddBuiltinOp::FindByKeys),
    ("save", DddBuiltinOp::Save),
    ("delete", DddBuiltinOp::Delete),
];

/// One search-body member kind. The `capability` clause is led by the real
/// `capability` token rather than an identifier, which is why its keyword
/// slot is [`None`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchMemberKind {
    /// `entity <qualified-name>`
    Entity,
    /// `text { ... }`
    Text,
    /// `filters { ... }`
    Filters,
    /// `sort { ... }`
    Sort,
    /// `document { ... }`
    Document,
    /// `ranking <...>`
    Ranking,
    /// `analyzer "<...>"`
    Analyzer,
    /// `pagination { ... }`
    Pagination,
    /// the `capability <name> (, <name>)*` clause — the same list grammar
    /// a service operation takes
    Capability,
}

/// The search-body member kinds, in canonical order: the parser's member
/// alternatives are built from this table in order, and the formatter sorts
/// a search body into this order whatever the source order.
pub(crate) const SEARCH_MEMBERS: [(SearchMemberKind, Option<&str>); 9] = [
    (SearchMemberKind::Entity, Some("entity")),
    (SearchMemberKind::Text, Some("text")),
    (SearchMemberKind::Filters, Some("filters")),
    (SearchMemberKind::Sort, Some(SORT)),
    (SearchMemberKind::Document, Some("document")),
    (SearchMemberKind::Ranking, Some("ranking")),
    (SearchMemberKind::Analyzer, Some(ANALYZER)),
    (SearchMemberKind::Pagination, Some("pagination")),
    (SearchMemberKind::Capability, None),
];

/// Whether the identifier starts a design declaration: the optional
/// `abstract` modifier or a stereotype keyword.
pub(crate) fn starts_design_decl(text: &str) -> bool {
    text == ABSTRACT || STEREOTYPES.iter().any(|(keyword, _)| *keyword == text)
}

/// The design flag introduced by the given identifier, if any.
pub(crate) fn flag_kind(text: &str) -> Option<DddFlagKind> {
    DESIGN_FLAGS
        .iter()
        .find(|(keyword, _)| *keyword == text)
        .map(|(_, kind)| *kind)
}

/// The keyword of a design flag, as written in the source.
pub(crate) fn flag_keyword(kind: DddFlagKind) -> &'static str {
    DESIGN_FLAGS
        .iter()
        .find(|(_, k)| *k == kind)
        .map(|(keyword, _)| *keyword)
        .expect("the design-flag table covers every DddFlagKind")
}

/// The built-in repository operation introduced by the given identifier,
/// if any.
pub(crate) fn builtin_from_keyword(text: &str) -> Option<DddBuiltinOp> {
    REPOSITORY_BUILTINS
        .iter()
        .find(|(keyword, _)| *keyword == text)
        .map(|(_, builtin)| *builtin)
}

/// The keyword of a built-in repository operation, as written in the source.
pub(crate) fn builtin_keyword(builtin: DddBuiltinOp) -> &'static str {
    REPOSITORY_BUILTINS
        .iter()
        .find(|(_, b)| *b == builtin)
        .map(|(keyword, _)| *keyword)
        .expect("the repository-builtin table covers every DddBuiltinOp")
}

/// The search-member kind led by the given token, if any.
pub(crate) fn search_member_kind(token: &Token<'_>) -> Option<SearchMemberKind> {
    match token {
        Token::Ident(text) => SEARCH_MEMBERS
            .iter()
            .find(|(_, keyword)| *keyword == Some(text))
            .map(|(kind, _)| *kind),
        Token::Capability => Some(SearchMemberKind::Capability),
        _ => None,
    }
}

/// The canonical rank of a search member's leading token: the row index in
/// [`SEARCH_MEMBERS`], so the formatter's stable sort puts members in table
/// order whatever the source order.
pub(crate) fn search_member_rank(token: &Token<'_>) -> Option<usize> {
    match token {
        Token::Ident(text) => SEARCH_MEMBERS
            .iter()
            .position(|(_, keyword)| *keyword == Some(*text)),
        Token::Capability => SEARCH_MEMBERS
            .iter()
            .position(|(_, keyword)| keyword.is_none()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{DddBuiltinOp, DddFlagKind, DddStereotype};
    use crate::fmt::format_ddd;

    /// The canonical orders, pinned independently of the tables. This is
    /// today's spec (mirrored by `docs/DDD.md`), so a deliberate table
    /// reorder fails here even though the parser and formatter would stay
    /// mutually consistent.
    #[test]
    fn canonical_orders_match_the_pinned_spec() {
        assert_eq!(
            DESIGN_FLAGS.map(|(keyword, _)| keyword),
            [
                "scaffold",
                "auditable",
                "optimisticLocking",
                "nonPersistent",
                "cache"
            ],
        );
        assert_eq!(
            SEARCH_MEMBERS.map(|(_, keyword)| keyword),
            [
                Some("entity"),
                Some("text"),
                Some("filters"),
                Some("sort"),
                Some("document"),
                Some("ranking"),
                Some("analyzer"),
                Some("pagination"),
                None,
            ],
        );
        assert_eq!(
            STEREOTYPES.map(|(keyword, _)| keyword),
            ["entity", "value", "dto"],
        );
        assert_eq!(
            REPOSITORY_BUILTINS.map(|(keyword, _)| keyword),
            [
                "findById",
                "findAll",
                "findByExample",
                "findByKeys",
                "save",
                "delete"
            ],
        );
    }

    /// Every AST variant has exactly one row in its table, so adding a flag,
    /// builtin, stereotype, or search-member kind to the AST without a
    /// table row (or duplicating one) fails.
    #[test]
    fn tables_cover_every_ast_variant_exactly_once() {
        for kind in [
            DddFlagKind::Scaffold,
            DddFlagKind::Auditable,
            DddFlagKind::OptimisticLocking,
            DddFlagKind::NonPersistent,
            DddFlagKind::Cache,
        ] {
            assert_eq!(DESIGN_FLAGS.iter().filter(|(_, k)| *k == kind).count(), 1);
        }
        for builtin in [
            DddBuiltinOp::FindById,
            DddBuiltinOp::FindAll,
            DddBuiltinOp::FindByExample,
            DddBuiltinOp::FindByKeys,
            DddBuiltinOp::Save,
            DddBuiltinOp::Delete,
        ] {
            assert_eq!(
                REPOSITORY_BUILTINS
                    .iter()
                    .filter(|(_, b)| *b == builtin)
                    .count(),
                1
            );
        }
        for stereotype in [
            DddStereotype::Entity,
            DddStereotype::Value,
            DddStereotype::Dto,
        ] {
            assert_eq!(
                STEREOTYPES.iter().filter(|(_, s)| *s == stereotype).count(),
                1
            );
        }
        for kind in [
            SearchMemberKind::Entity,
            SearchMemberKind::Text,
            SearchMemberKind::Filters,
            SearchMemberKind::Sort,
            SearchMemberKind::Document,
            SearchMemberKind::Ranking,
            SearchMemberKind::Analyzer,
            SearchMemberKind::Pagination,
            SearchMemberKind::Capability,
        ] {
            assert_eq!(SEARCH_MEMBERS.iter().filter(|(k, _)| *k == kind).count(), 1);
        }
    }

    /// The keyword helpers round-trip through the tables: keyword → variant
    /// → keyword is the identity, and every row's keyword is discoverable
    /// from its variant alone (this is what the AST's `keyword` methods
    /// rely on).
    #[test]
    fn keyword_helpers_round_trip_through_the_tables() {
        for (keyword, kind) in DESIGN_FLAGS {
            assert_eq!(flag_kind(keyword), Some(kind));
            assert_eq!(flag_keyword(kind), keyword);
        }
        for (keyword, builtin) in REPOSITORY_BUILTINS {
            assert_eq!(builtin_from_keyword(keyword), Some(builtin));
            assert_eq!(builtin_keyword(builtin), keyword);
        }
        assert_eq!(flag_kind("nope"), None);
        assert_eq!(builtin_from_keyword("nope"), None);
    }

    /// The search-member ranks are exactly the table positions, so the
    /// formatter's stable sort reproduces the table order.
    #[test]
    fn search_member_ranks_follow_the_table() {
        for (rank, (_, keyword)) in SEARCH_MEMBERS.iter().enumerate() {
            let token = match keyword {
                Some(keyword) => Token::Ident(keyword),
                None => Token::Capability,
            };
            assert_eq!(search_member_rank(&token), Some(rank));
            assert_eq!(search_member_kind(&token), Some(SEARCH_MEMBERS[rank].0));
        }
        assert_eq!(search_member_rank(&Token::Ident("mystery")), None);
        assert_eq!(search_member_kind(&Token::Ident("mystery")), None);
    }

    /// A `.ddd` sample whose flags and search members are written in the
    /// *reverse* of the table order renders with both groups in table
    /// order — the formatter's canonical orders are derivable from the
    /// tables. (The parser's alternatives are built from the same tables in
    /// the same order, so parser and formatter cannot disagree without a
    /// table mutation, which the pinned test catches.)
    #[test]
    fn fmt_canonical_order_is_derived_from_the_tables() {
        let flags = DESIGN_FLAGS
            .iter()
            .rev()
            .map(|(keyword, _)| *keyword)
            .collect::<Vec<_>>()
            .join(" ");
        let source = [
            "application Demo {".to_string(),
            "  module demo {".to_string(),
            format!("    entity Widget {flags} repository WidgetRepository {{"),
            "      delete;".to_string(),
            "      findById;".to_string(),
            "    }".to_string(),
            "    search WidgetSearch {".to_string(),
            "      capability SearchWidgets".to_string(),
            "      pagination {".to_string(),
            "        cursor".to_string(),
            "      }".to_string(),
            "      analyzer \"english\"".to_string(),
            "      ranking bm25".to_string(),
            "      document {".to_string(),
            "        headline = title;".to_string(),
            "      }".to_string(),
            "      sort {".to_string(),
            "        title".to_string(),
            "      }".to_string(),
            "      filters {".to_string(),
            "        genre".to_string(),
            "      }".to_string(),
            "      text {".to_string(),
            "        title boost 3".to_string(),
            "      }".to_string(),
            "      entity Widget".to_string(),
            "    }".to_string(),
            "  }".to_string(),
            "}".to_string(),
            String::new(),
        ]
        .join("\n");
        let formatted = format_ddd(&source).unwrap();

        // The design line emits the flags in table order.
        let design_line = formatted
            .lines()
            .find(|line| line.contains("entity Widget"))
            .expect("the design declaration survives formatting");
        let mut last = design_line.find("Widget").unwrap();
        for (keyword, _) in DESIGN_FLAGS {
            let at = design_line[last..]
                .find(keyword)
                .unwrap_or_else(|| panic!("`{keyword}` missing from the design line"));
            assert!(at > 0, "`{keyword}` overlaps the design's name");
            last += at;
        }

        // The search body emits the members in table order.
        let (_, search_body) = formatted
            .split_once("search WidgetSearch")
            .expect("the search declaration survives formatting");
        let mut last = 0;
        for (_, keyword) in SEARCH_MEMBERS
            .iter()
            .take_while(|(_, keyword)| keyword.is_some())
        {
            let keyword = keyword.unwrap();
            let at = search_body[last..]
                .find(keyword)
                .unwrap_or_else(|| panic!("`{keyword}` missing from the search body"));
            assert!(at > 0, "`{keyword}` overlaps the previous member");
            last += at;
        }
    }
}
