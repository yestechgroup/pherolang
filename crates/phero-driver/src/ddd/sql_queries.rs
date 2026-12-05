//! DD10 checked SQL repository queries (issue pherolang#505): the
//! `sql "<path>"` clause of a declared repository operation.
//!
//! A SQL query is a **read-only data query**: joins, CTEs, window functions
//! and aggregation over the persisted model, returned as a DTO. It
//! complements the DD9 typed-predicate query, which stays the aggregate
//! finder. The compiler checks everything it can decide **without a
//! database schema** (the physical schema is a backend decision —
//! pherolang#506 tracks sharing it):
//!
//! 1. **The file** — the host must provide the referenced text (resolved
//!    relative to the declaring `.ddd` file, the machine-reference
//!    discipline). `E0420`.
//! 2. **Syntax** — exactly one PostgreSQL statement that parses. `E0421`.
//! 3. **Read-only** — a `SELECT` (or set operation, CTEs included) with no
//!    data-modifying CTE, no `SELECT … INTO`, no `FOR UPDATE/SHARE` lock,
//!    and no call to a side-effecting or session-altering function
//!    (`set_config`, `nextval`, advisory locks, server file access, …): a
//!    query must not be a backdoor round row-level security or tenant
//!    isolation. `E0422`. The read-only operation shape (no body, no
//!    `throws`) reuses DD9's `E0396`.
//! 4. **Parameters** — only named `:param` placeholders, each naming a
//!    declared parameter of a scalar type (`E0423`); a declared parameter
//!    the SQL never binds is a warning (`E0424`).
//! 5. **Result** — the return type is a DTO (`E0425`); the projection is
//!    explicit, named and duplicate-free (`E0426`); and its columns bind the
//!    DTO's members one-to-one by the [`SqlQuerySpec::column_binds_member`]
//!    rule (`E0427`, checked once every DTO shape has lowered).
//!
//! Table/column names and types are **not** checked here: the consumer that
//! owns the physical schema checks them (codegraph at generation time, and
//! the generated application against a live database).
//!
//! All parsing goes through the small adapter at the bottom of this module,
//! the one place that knows the SQL engine (`polyglot-sql`, behind the
//! default `sql` feature). Built without it (the Studio worker, ADR 0016),
//! only the engine-free checks run: E0420, E0425 and the E0396 shape.

use phero_diagnostics::ddd::{
    E_QUERY_READ_ONLY, E_SQL_COLUMN_MISMATCH, E_SQL_NOT_PROVIDED, E_SQL_NOT_READ_ONLY, E_SQL_PARAM,
    E_SQL_PROJECTION, E_SQL_RETURN, E_SQL_SYNTAX, E_SQL_UNUSED_PARAM,
};
use phero_ir::ddd::{DddModel, DddParam, DddTypeRef, SqlQuerySpec};
use phero_ir::TypeRef;
use phero_parser::Span;
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;
use crate::imports::MachineSources;

/// The provided text of one `sql "<path>"` clause, keyed by the clause span
/// (spans are combined-source in an application compile, so the key is
/// unique across the root and its fragments).
#[derive(Debug, Clone)]
pub(crate) struct SqlText {
    /// The `sql "<path>"` clause span.
    pub(crate) span: Span,
    /// The SQL text the host provided.
    pub(crate) text: String,
}

/// Stage 1.5 — the SQL references of one file's modules: every repository
/// operation's `sql "<path>"` text is looked up in the provided companion
/// sources under **the declaring file's path**. A miss is `E0420`; the
/// operation then contributes no SQL spec (the diagnostic blocks the
/// artifact).
pub(crate) fn resolve_sql_references(
    path: &str,
    modules: &[dsl::DddModule],
    sources: &MachineSources,
    local: &mut Vec<Diagnostic>,
) -> Vec<SqlText> {
    let mut texts = Vec::new();
    for module in modules {
        for design in &module.designs {
            let Some(repository) = &design.repository else {
                continue;
            };
            for op in &repository.operations {
                let Some(sql) = &op.sql else {
                    continue;
                };
                match sources.get(path, &sql.path) {
                    Some(text) => texts.push(SqlText {
                        span: sql.span,
                        text: text.to_string(),
                    }),
                    None => local.push(
                        Diagnostic::error(
                            format!(
                                "{E_SQL_NOT_PROVIDED} referenced SQL file '{}' was not provided",
                                sql.path
                            ),
                            Some(sql.span),
                        )
                        .with_help(
                            "the path resolves relative to the declaring design file; create \
                             the file or fix the spelling"
                                .to_string(),
                        ),
                    ),
                }
            }
        }
    }
    texts
}

/// The deferred projection check of one SQL query: run once every DTO shape
/// has lowered (a DTO may be declared after the repository that returns it).
#[derive(Debug, Clone)]
pub(crate) struct SqlColumnCheck {
    /// The human context ("operation 'x' of repository 'Y'").
    pub(crate) label: String,
    /// The `sql "<path>"` clause span.
    pub(crate) span: Span,
    /// The `.sql` path as written.
    pub(crate) path: String,
    /// The DTO boundary the operation returns.
    pub(crate) dto: String,
    /// The checked projection names.
    pub(crate) columns: Vec<String>,
}

/// The scope one SQL query checks against.
pub(crate) struct SqlCheck<'a> {
    /// The human context the messages embed.
    pub(crate) label: String,
    /// The operation's declared parameters.
    pub(crate) params: &'a [DddParam],
    /// The lowered return type, when it resolved.
    pub(crate) return_type: Option<&'a DddTypeRef>,
    /// Every provided SQL text of the compile.
    pub(crate) texts: &'a [SqlText],
}

/// Lowers one SQL query operation, or `None` when the operation is not a SQL
/// query or any check failed (errors land in `local`; the caller drops the
/// artifact on any error, so a partial spec never ships). On success the
/// deferred projection check is returned alongside the spec.
pub(crate) fn lower_sql(
    operation: &dsl::DddRepositoryOp,
    check: SqlCheck<'_>,
    local: &mut Vec<Diagnostic>,
) -> Option<(SqlQuerySpec, Option<SqlColumnCheck>)> {
    let sql = operation.sql.as_ref()?;
    let label = check.label.as_str();
    let span = Some(sql.span);
    let mut ok = true;

    // --- read-only operation shape (E0396) ----------------------------------
    if operation.body.is_some() {
        local.push(Diagnostic::error(
            format!("{E_QUERY_READ_ONLY} {label} carries a statement body; a query is read-only"),
            Some(operation.span),
        ));
        ok = false;
    }
    if !operation.throws.is_empty() {
        local.push(Diagnostic::error(
            format!(
                "{E_QUERY_READ_ONLY} {label} declares `throws`; a query raises no declared error"
            ),
            Some(operation.throws[0].span),
        ));
        ok = false;
    }

    // --- return type (E0425) ------------------------------------------------
    let dto = match check.return_type {
        Some(DddTypeRef::Dto { dto }) => Some(dto.clone()),
        Some(DddTypeRef::Domain(_)) => {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_SQL_RETURN} {label} returns a domain type; a SQL query returns a DTO"
                    ),
                    operation.return_type.as_ref().map(|type_ref| type_ref.span),
                )
                .with_help(
                    "declare a `dto` whose members name the query's columns: a projection \
                     is not an aggregate, so it never rehydrates an entity"
                        .to_string(),
                ),
            );
            ok = false;
            None
        }
        // An unresolved return type is already reported.
        None => None,
    };

    // The text was resolved at stage 1.5; a miss is already E0420.
    let text = check.texts.iter().find(|text| text.span == sql.span)?;

    // --- syntax (E0421) ------------------------------------------------------
    let analysed = match engine::analyse(&text.text) {
        Ok(Some(analysed)) => analysed,
        // Built without the SQL engine (the Studio worker): the text is
        // carried but not analysed, so there is nothing more to check here.
        Ok(None) => {
            return ok.then(|| {
                (
                    SqlQuerySpec::new(sql.path.clone(), text.text.clone(), Vec::new(), Vec::new()),
                    None,
                )
            });
        }
        Err(message) => {
            local.push(Diagnostic::error(
                format!(
                    "{E_SQL_SYNTAX} SQL file '{}' of {label} is not a single PostgreSQL \
                     statement: {message}",
                    sql.path
                ),
                span,
            ));
            return None;
        }
    };

    // --- read-only (E0422) ---------------------------------------------------
    for problem in &analysed.writes {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_SQL_NOT_READ_ONLY} SQL file '{}' of {label} is not read-only: {problem}",
                    sql.path
                ),
                span,
            )
            .with_help(
                "a SQL repository query is a read: write a plain SELECT (CTEs, joins and \
                 window functions are fine); model writes as repository operations"
                    .to_string(),
            ),
        );
        ok = false;
    }

    // --- parameters (E0423, E0424) ------------------------------------------
    for positional in &analysed.positional {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_SQL_PARAM} SQL file '{}' of {label} uses the positional placeholder \
                     '{positional}'; bind parameters by name",
                    sql.path
                ),
                span,
            )
            .with_help("write `:paramName`, naming a parameter of the operation".to_string()),
        );
        ok = false;
    }
    for name in &analysed.params {
        match check.params.iter().find(|param| &param.name == name) {
            None => {
                let declared: std::collections::BTreeSet<String> = check
                    .params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect();
                let help = match phero_diagnostics::did_you_mean_adaptive(name, &declared) {
                    Some(suggestion) => format!("did you mean ':{suggestion}'?"),
                    None if declared.is_empty() => {
                        "the operation declares no parameters".to_string()
                    }
                    None => format!(
                        "declared parameters: {}",
                        declared.into_iter().collect::<Vec<_>>().join(", ")
                    ),
                };
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_SQL_PARAM} SQL file '{}' of {label} binds ':{name}', which \
                             names no parameter of the operation",
                            sql.path
                        ),
                        span,
                    )
                    .with_help(help),
                );
                ok = false;
            }
            Some(param) if !is_scalar(&param.type_) => {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_SQL_PARAM} parameter '{name}' of {label} is bound by SQL but \
                             is not a scalar type"
                        ),
                        span,
                    )
                    .with_help(
                        "a SQL placeholder binds one column value: pass an id, a primitive, \
                         an enum or a datatype, not an entity, value object or DTO"
                            .to_string(),
                    ),
                );
                ok = false;
            }
            Some(_) => {}
        }
    }
    for param in check.params {
        if !analysed.params.contains(&param.name) {
            local.push(Diagnostic::warning(
                format!(
                    "{E_SQL_UNUSED_PARAM} parameter '{}' of {label} is never bound by SQL file \
                     '{}'",
                    param.name, sql.path
                ),
                span,
            ));
        }
    }

    // --- projection (E0426) -------------------------------------------------
    let mut columns: Vec<String> = Vec::new();
    for column in &analysed.columns {
        match column {
            engine::Column::Star(table) => {
                let star = table.as_ref().map_or("*".to_string(), |t| format!("{t}.*"));
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_SQL_PROJECTION} SQL file '{}' of {label} selects '{star}'; a \
                             checked query lists its columns",
                            sql.path
                        ),
                        span,
                    )
                    .with_help(
                        "name each column (alias it with `AS` to match a DTO member) so the \
                         projection can be checked against the DTO"
                            .to_string(),
                    ),
                );
                ok = false;
            }
            engine::Column::Unnamed(index) => {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_SQL_PROJECTION} SQL file '{}' of {label}: output column {} has \
                             no name",
                            sql.path,
                            index + 1
                        ),
                        span,
                    )
                    .with_help("alias the expression with `AS <member>`".to_string()),
                );
                ok = false;
            }
            engine::Column::Named(name) => {
                if columns.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
                    local.push(Diagnostic::error(
                        format!(
                            "{E_SQL_PROJECTION} SQL file '{}' of {label} produces column \
                             '{name}' more than once",
                            sql.path
                        ),
                        span,
                    ));
                    ok = false;
                } else {
                    columns.push(name.clone());
                }
            }
        }
    }

    if !ok {
        return None;
    }
    let column_check = dto.map(|dto| SqlColumnCheck {
        label: check.label.clone(),
        span: sql.span,
        path: sql.path.clone(),
        dto,
        columns: columns.clone(),
    });
    Some((
        SqlQuerySpec::new(
            sql.path.clone(),
            text.text.clone(),
            analysed.params,
            columns,
        ),
        column_check,
    ))
}

/// Stage 6.7 — the deferred projection checks (E0427): every output column
/// binds a member of the returned DTO and every member is bound.
pub(crate) fn check_sql_columns(checks: &[SqlColumnCheck], model: &DddModel) -> Vec<Diagnostic> {
    let mut local = Vec::new();
    for check in checks {
        let shape = model
            .modules
            .iter()
            .flat_map(|module| module.designs.iter())
            .filter_map(|design| design.dto_shape.as_ref())
            .find(|shape| shape.name == check.dto);
        let Some(shape) = shape else {
            // An unknown DTO is reported by the signature check.
            continue;
        };
        for column in &check.columns {
            if !shape
                .members
                .iter()
                .any(|member| SqlQuerySpec::column_binds_member(column, &member.name))
            {
                let members: Vec<String> = shape
                    .members
                    .iter()
                    .map(|member| member.name.clone())
                    .collect();
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_SQL_COLUMN_MISMATCH} column '{column}' of SQL file '{}' ({}) \
                             binds no member of DTO '{}'",
                            check.path, check.label, check.dto
                        ),
                        Some(check.span),
                    )
                    .with_help(format!(
                        "a column binds a member of the same name or its snake_case spelling; \
                         '{}' declares: {}",
                        check.dto,
                        members.join(", ")
                    )),
                );
            }
        }
        for member in &shape.members {
            if !check
                .columns
                .iter()
                .any(|column| SqlQuerySpec::column_binds_member(column, &member.name))
            {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_SQL_COLUMN_MISMATCH} member '{}' of DTO '{}' is produced by no \
                             column of SQL file '{}' ({})",
                            member.name, check.dto, check.path, check.label
                        ),
                        Some(check.span),
                    )
                    .with_help(format!(
                        "select a column named '{}' (or '{}')",
                        member.name,
                        SqlQuerySpec::snake_case(&member.name)
                    )),
                );
            }
        }
    }
    local
}

/// Whether a parameter type binds as one SQL value: a primitive, an enum, a
/// datatype (ids included) or a vocabulary term. A collection of those binds
/// as a Postgres array (`= ANY(:ids)`).
fn is_scalar(type_: &DddTypeRef) -> bool {
    matches!(
        type_,
        DddTypeRef::Domain(
            TypeRef::Primitive(_)
                | TypeRef::Enum { .. }
                | TypeRef::Datatype { .. }
                | TypeRef::Vocabulary { .. }
        )
    )
}

/// The engine stand-in when the crate is built without the `sql` feature
/// (the Studio worker): nothing is analysed.
#[cfg(not(feature = "sql"))]
mod engine {
    // The shapes the checks match on; never built without the engine.
    #[allow(dead_code)]
    pub(super) enum Column {
        Named(String),
        Star(Option<String>),
        Unnamed(usize),
    }

    pub(super) struct Analysis {
        pub(super) params: Vec<String>,
        pub(super) positional: Vec<String>,
        pub(super) writes: Vec<String>,
        pub(super) columns: Vec<Column>,
    }

    pub(super) fn analyse(_sql: &str) -> Result<Option<Analysis>, String> {
        Ok(None)
    }
}

/// The adapter over the SQL engine: the only code that knows `polyglot-sql`,
/// so the engine can be swapped (it is pre-1.0) without touching the checks.
#[cfg(feature = "sql")]
mod engine {
    use polyglot_sql::expressions::{Expression, ParameterStyle};
    use polyglot_sql::{AnalyzeQueryOptions, DialectType, ExpressionWalk};

    /// One output column of the query's projection.
    pub(super) enum Column {
        /// A named column (an alias, or a bare column reference).
        Named(String),
        /// `*` or `t.*`, with the table qualifier when written.
        Star(Option<String>),
        /// An expression without a name, by zero-based position.
        Unnamed(usize),
    }

    /// What the checks need from one SQL text.
    pub(super) struct Analysis {
        /// The distinct `:name` placeholders, sorted.
        pub(super) params: Vec<String>,
        /// Placeholders in a non-named style (`$1`, `?`), as written.
        pub(super) positional: Vec<String>,
        /// Why the statement is not a pure read, one entry per problem.
        pub(super) writes: Vec<String>,
        /// The output columns in projection order.
        pub(super) columns: Vec<Column>,
    }

    /// Functions a read-only query may not call: they write, alter the
    /// session (and with it row-level security), or reach outside the
    /// database. Compared case-insensitively on the unqualified name.
    const FORBIDDEN_FUNCTIONS: &[&str] = &[
        "set_config",
        "nextval",
        "setval",
        "pg_advisory_lock",
        "pg_advisory_lock_shared",
        "pg_advisory_xact_lock",
        "pg_advisory_xact_lock_shared",
        "pg_try_advisory_lock",
        "pg_try_advisory_lock_shared",
        "pg_try_advisory_xact_lock",
        "pg_try_advisory_xact_lock_shared",
        "pg_advisory_unlock",
        "pg_advisory_unlock_all",
        "pg_cancel_backend",
        "pg_terminate_backend",
        "pg_reload_conf",
        "pg_rotate_logfile",
        "pg_read_file",
        "pg_read_binary_file",
        "pg_ls_dir",
        "pg_stat_file",
        "lo_import",
        "lo_export",
        "dblink",
        "dblink_exec",
        "pg_notify",
    ];

    pub(super) fn analyse(sql: &str) -> Result<Option<Analysis>, String> {
        let statements =
            polyglot_sql::parse(sql, DialectType::PostgreSQL).map_err(|error| error.to_string())?;
        let statement = match statements.as_slice() {
            [single] => single,
            [] => return Err("the file holds no statement".to_string()),
            many => return Err(format!("the file holds {} statements", many.len())),
        };

        let mut writes: Vec<String> = Vec::new();
        if !matches!(
            statement,
            Expression::Select(_)
                | Expression::Union(_)
                | Expression::Intersect(_)
                | Expression::Except(_)
        ) {
            writes.push(format!(
                "the statement is {} {}, not a SELECT",
                article(statement.variant_name()),
                statement.variant_name().to_ascii_uppercase()
            ));
        }

        let mut params: Vec<String> = Vec::new();
        let mut positional: Vec<String> = Vec::new();
        for node in statement.dfs() {
            match node {
                Expression::Insert(_)
                | Expression::Update(_)
                | Expression::Delete(_)
                | Expression::Merge(_)
                    if !std::ptr::eq(node, statement) =>
                {
                    writes.push(format!(
                        "it contains a data-modifying {}",
                        node.variant_name().to_ascii_uppercase()
                    ));
                }
                Expression::Select(select) => {
                    if select.into.is_some() {
                        writes.push("it uses SELECT … INTO, which creates a table".to_string());
                    }
                    if !select.locks.is_empty() {
                        writes.push(
                            "it takes a row lock (FOR UPDATE/SHARE); a read takes none".to_string(),
                        );
                    }
                }
                Expression::Function(function) => {
                    let name = function
                        .name
                        .rsplit('.')
                        .next()
                        .unwrap_or(&function.name)
                        .to_ascii_lowercase();
                    if FORBIDDEN_FUNCTIONS.contains(&name.as_str()) {
                        writes.push(format!(
                            "it calls {name}(), which writes or alters the session"
                        ));
                    }
                }
                Expression::Parameter(parameter) => match (&parameter.style, &parameter.name) {
                    (ParameterStyle::Colon, Some(name)) => {
                        if !params.contains(name) {
                            params.push(name.clone());
                        }
                    }
                    (ParameterStyle::Dollar, _) => positional.push(format!(
                        "${}",
                        parameter
                            .index
                            .map(|index| index.to_string())
                            .or_else(|| parameter.name.clone())
                            .unwrap_or_default()
                    )),
                    (ParameterStyle::Question, _) => positional.push("?".to_string()),
                    (style, name) => {
                        positional.push(format!("{style:?} {}", name.clone().unwrap_or_default()))
                    }
                },
                Expression::Placeholder(_) => positional.push("?".to_string()),
                _ => {}
            }
        }
        params.sort();
        writes.dedup();

        let columns = if writes.is_empty() {
            projection(sql)?
        } else {
            Vec::new()
        };
        Ok(Some(Analysis {
            params,
            positional,
            writes,
            columns,
        }))
    }

    /// The output columns of a read query (no schema: names only).
    fn projection(sql: &str) -> Result<Vec<Column>, String> {
        let analysis = polyglot_sql::analyze_query(
            sql,
            AnalyzeQueryOptions {
                complexity_guard: None,
                dialect: DialectType::PostgreSQL,
                schema: None,
            },
        )
        .map_err(|error| error.to_string())?;
        Ok(analysis
            .projections
            .into_iter()
            .map(|projection| {
                if projection.is_star {
                    Column::Star(projection.star_table)
                } else {
                    match projection.name {
                        Some(name) if !name.is_empty() && name != "?column?" => Column::Named(name),
                        _ => Column::Unnamed(projection.index),
                    }
                }
            })
            .collect())
    }

    fn article(word: &str) -> &'static str {
        match word.chars().next() {
            Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
            _ => "a",
        }
    }
}
