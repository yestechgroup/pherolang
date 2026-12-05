//! DD10 (issue pherolang#505): checked SQL repository queries.
//!
//! A `sql "<path>"` operation's file is checked without a database schema:
//! one read-only PostgreSQL statement, named placeholders naming scalar
//! parameters, and an explicit projection that binds the returned DTO.

use phero_driver::compile_ddd_str;
use phero_ir::ddd::{RepositoryOperation, SqlDialect};

const DOMAIN: &str = r#"
package demo.crew

type WorkerId wraps String

class Worker {
    id readonly String workerNo
    String name
}

class Employment {
    id readonly String employmentNo
    refers Worker[1] worker
    date startDate
}
"#;

const HISTORY_SQL: &str = r#"
WITH worker_history AS (
    SELECT et.effective_from, et.effective_to, pr.hourly_rate
    FROM employment e
    JOIN employment_terms et ON et.employment_id = e.id
    JOIN pay_rate pr ON pr.employment_id = e.id
    WHERE e.worker_id = :workerId
)
SELECT effective_from, effective_to, hourly_rate AS "hourlyRate"
FROM worker_history
WHERE effective_from < :periodEnd
  AND (effective_to IS NULL OR effective_to > :periodStart)
ORDER BY effective_from;
"#;

const DTO: &str = r#"
        dto EmploymentHistory {
            date effectiveFrom;
            date effectiveTo;
            double hourlyRate;
        }"#;

/// A design whose Employment repository carries `op`, plus `extra` designs.
fn design(op: &str, extra: &str) -> String {
    format!(
        r#"import "domain.mox"

application Crew {{
    base demo.crew
    module employment {{
        entity Employment repository EmploymentRepository {{
            findById;
{op}
        }}
{extra}
    }}
}}
"#
    )
}

fn compile_with(op: &str, extra: &str, sql: Option<&str>) -> phero_driver::DddCompilation {
    let mut inputs = phero_driver::CompileInputs::from_domains(&[(
        "domain.mox".to_string(),
        DOMAIN.to_string(),
    )]);
    if let Some(sql) = sql {
        inputs = inputs.with_machines([(
            "app.ddd".to_string(),
            "queries/history.sql".to_string(),
            sql.to_string(),
        )]);
    }
    compile_ddd_str("app.ddd", &design(op, extra), &inputs)
}

const HISTORY_OP: &str = r#"            EmploymentHistory[] historyFor(WorkerId workerId, date periodStart, date periodEnd)
                sql "queries/history.sql"
                capability ReadEmployment;"#;

fn compile_sql(sql: &str) -> phero_driver::DddCompilation {
    compile_with(HISTORY_OP, DTO, Some(sql))
}

fn operation(compilation: &phero_driver::DddCompilation, name: &str) -> RepositoryOperation {
    let model = compilation.model.as_ref().expect("the design compiles");
    model
        .modules
        .iter()
        .flat_map(|module| module.designs.iter())
        .filter_map(|design| design.repository.as_ref())
        .flat_map(|repository| repository.operations.iter())
        .find(|operation| operation.name == name)
        .expect("the operation is declared")
        .clone()
}

fn errors(compilation: &phero_driver::DddCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

/// Asserts the design does not lower and one diagnostic contains every
/// needle.
fn assert_error(compilation: &phero_driver::DddCompilation, needles: &[&str]) {
    assert!(
        compilation.model.is_none(),
        "the design must not lower: {:?}",
        errors(compilation)
    );
    assert_has(compilation, needles);
}

fn assert_has(compilation: &phero_driver::DddCompilation, needles: &[&str]) {
    let found = compilation.diagnostics.iter().any(|(_, diagnostic)| {
        needles
            .iter()
            .all(|needle| diagnostic.message.contains(needle))
    });
    assert!(
        found,
        "no diagnostic contains {needles:?}: {:#?}",
        errors(compilation)
    );
}

// --- positive ----------------------------------------------------------------

#[test]
fn a_sql_query_lowers_its_checked_spec() {
    let compilation = compile_sql(HISTORY_SQL);
    assert!(
        compilation.diagnostics.is_empty(),
        "{:#?}",
        errors(&compilation)
    );
    let operation = operation(&compilation, "historyFor");
    assert!(operation.query.is_none());
    let sql = operation.sql.as_ref().expect("the sql spec lowers");
    assert_eq!(sql.path, "queries/history.sql");
    assert_eq!(sql.source, HISTORY_SQL);
    assert_eq!(sql.dialect, SqlDialect::Postgresql);
    assert!(sql.read_only);
    assert_eq!(sql.params, vec!["periodEnd", "periodStart", "workerId"]);
    assert_eq!(
        sql.columns,
        vec!["effective_from", "effective_to", "hourlyRate"]
    );
    assert_eq!(operation.capabilities.len(), 1);
}

#[test]
fn the_spec_survives_the_wire() {
    let compilation = compile_sql(HISTORY_SQL);
    let model = compilation.model.expect("the design compiles");
    let json = model.to_json().expect("serializes");
    assert!(json.contains("\"sql\""));
    let back = phero_ir::ddd::DddModel::from_json(&json).expect("round-trips");
    assert_eq!(back, model);
}

#[test]
fn a_single_row_query_and_array_parameters_are_accepted() {
    let compilation = compile_with(
        r#"            EmploymentHistory latestFor(WorkerId[] workerIds)
                sql "queries/history.sql";"#,
        DTO,
        Some(
            "SELECT effective_from, effective_to, hourly_rate FROM employment_terms \
             WHERE worker_id = ANY(:workerIds) LIMIT 1",
        ),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "{:#?}",
        errors(&compilation)
    );
}

// --- E0420 / E0421 ----------------------------------------------------------

#[test]
fn an_unprovided_file_is_e0420() {
    let compilation = compile_with(HISTORY_OP, DTO, None);
    assert_error(
        &compilation,
        &["E0420", "referenced SQL file 'queries/history.sql'"],
    );
}

#[test]
fn a_syntax_error_is_e0421_with_its_position() {
    let compilation = compile_sql("SELEC effective_from FROM employment_terms");
    assert_error(&compilation, &["E0421", "line 1"]);
}

#[test]
fn two_statements_are_e0421() {
    let compilation = compile_sql("SELECT 1 AS a; SELECT 2 AS b");
    assert_error(&compilation, &["E0421", "2 statements"]);
}

// --- E0422 -------------------------------------------------------------------

#[test]
fn an_update_is_not_read_only() {
    let compilation = compile_sql("UPDATE pay_rate SET hourly_rate = 0 WHERE id = :workerId");
    assert_error(&compilation, &["E0422", "UPDATE"]);
}

#[test]
fn a_data_modifying_cte_is_not_read_only() {
    let compilation = compile_sql(
        "WITH gone AS (DELETE FROM pay_rate RETURNING id) \
         SELECT id AS effective_from FROM gone",
    );
    assert_error(&compilation, &["E0422", "data-modifying DELETE"]);
}

#[test]
fn a_row_lock_is_not_read_only() {
    let compilation = compile_sql(
        "SELECT effective_from, effective_to, hourly_rate FROM employment_terms FOR UPDATE",
    );
    assert_error(&compilation, &["E0422", "FOR UPDATE"]);
}

#[test]
fn select_into_is_not_read_only() {
    let compilation = compile_sql(
        "SELECT effective_from, effective_to, hourly_rate INTO scratch FROM employment_terms",
    );
    assert_error(&compilation, &["E0422", "INTO"]);
}

#[test]
fn set_config_is_not_read_only() {
    let compilation = compile_sql(
        "SELECT set_config('app.organization_id', :workerId, true) AS effective_from, \
         1 AS effective_to, 2 AS hourly_rate",
    );
    assert_error(&compilation, &["E0422", "set_config()"]);
}

// --- E0423 / E0424 -----------------------------------------------------------

#[test]
fn an_unknown_placeholder_is_e0423_with_a_suggestion() {
    let compilation = compile_sql(&HISTORY_SQL.replace(":workerId", ":workerID"));
    assert_error(&compilation, &["E0423", "':workerID'"]);
    let help = compilation
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.contains("E0423"))
        .and_then(|(_, diagnostic)| diagnostic.help.clone())
        .unwrap_or_default();
    assert!(help.contains(":workerId"), "help: {help}");
}

#[test]
fn a_positional_placeholder_is_e0423() {
    let compilation = compile_sql(&HISTORY_SQL.replace(":workerId", "$1"));
    assert_error(&compilation, &["E0423", "positional placeholder '$1'"]);
}

#[test]
fn an_entity_parameter_is_e0423() {
    let compilation = compile_with(
        r#"            EmploymentHistory[] forWorker(Worker worker)
                sql "queries/history.sql";"#,
        DTO,
        Some(
            "SELECT effective_from, effective_to, hourly_rate FROM employment_terms \
             WHERE worker_id = :worker",
        ),
    );
    assert_error(&compilation, &["E0423", "not a scalar type"]);
}

#[test]
fn an_unbound_parameter_is_a_warning_only() {
    let compilation = compile_sql(
        "SELECT effective_from, effective_to, hourly_rate FROM employment_terms \
         WHERE worker_id = :workerId",
    );
    assert!(
        compilation.model.is_some(),
        "warnings do not block: {:#?}",
        errors(&compilation)
    );
    assert_has(&compilation, &["E0424", "'periodStart'"]);
    assert_has(&compilation, &["E0424", "'periodEnd'"]);
}

// --- E0425 / E0426 / E0427 ---------------------------------------------------

#[test]
fn a_domain_return_type_is_e0425() {
    let compilation = compile_with(
        r#"            Employment[] all()
                sql "queries/history.sql";"#,
        DTO,
        Some("SELECT employment_no FROM employment"),
    );
    assert_error(&compilation, &["E0425", "returns a domain type"]);
}

#[test]
fn a_star_projection_is_e0426() {
    let compilation = compile_sql("SELECT et.* FROM employment_terms et WHERE et.worker_id = :workerId AND :periodStart < :periodEnd");
    assert_error(&compilation, &["E0426", "'et.*'"]);
}

#[test]
fn a_duplicate_column_is_e0426() {
    let compilation = compile_sql(
        "SELECT effective_from, effective_to, hourly_rate, effective_from \
         FROM employment_terms WHERE worker_id = :workerId \
         AND :periodStart < :periodEnd",
    );
    assert_error(&compilation, &["E0426", "more than once"]);
}

#[test]
fn an_extra_column_is_e0427() {
    let compilation = compile_sql(
        "SELECT effective_from, effective_to, hourly_rate, weekly_hours \
         FROM employment_terms WHERE worker_id = :workerId \
         AND :periodStart < :periodEnd",
    );
    assert_error(
        &compilation,
        &["E0427", "column 'weekly_hours'", "EmploymentHistory"],
    );
}

#[test]
fn a_missing_member_is_e0427() {
    let compilation = compile_sql(
        "SELECT effective_from, effective_to FROM employment_terms \
         WHERE worker_id = :workerId AND :periodStart < :periodEnd",
    );
    assert_error(&compilation, &["E0427", "member 'hourlyRate'"]);
}

#[test]
fn the_dto_may_be_declared_after_the_repository() {
    // The projection check is deferred until every DTO shape lowered; DTO
    // is placed after the repository design in `design` already, so this
    // pins the order explicitly with a second module.
    let source = format!(
        r#"import "domain.mox"

application Crew {{
    base demo.crew
    module employment {{
        entity Employment repository EmploymentRepository {{
{HISTORY_OP}
        }}
    }}
    module reporting {{
{DTO}
    }}
}}
"#
    );
    let inputs = phero_driver::CompileInputs::from_domains(&[(
        "domain.mox".to_string(),
        DOMAIN.to_string(),
    )])
    .with_machines([(
        "app.ddd".to_string(),
        "queries/history.sql".to_string(),
        HISTORY_SQL.to_string(),
    )]);
    let compilation = compile_ddd_str("app.ddd", &source, &inputs);
    assert!(
        compilation.diagnostics.is_empty(),
        "{:#?}",
        errors(&compilation)
    );
}

// --- read-only operation shape (E0396) ---------------------------------------

#[test]
fn a_sql_query_with_throws_is_e0396() {
    let compilation = compile_with(
        r#"            EmploymentHistory[] historyFor(WorkerId workerId, date periodStart, date periodEnd)
                throws NotFound
                sql "queries/history.sql";"#,
        &format!("{DTO}\n        error NotFound {{ }}"),
        Some(HISTORY_SQL),
    );
    assert_has(&compilation, &["E0396", "declares `throws`"]);
}

// --- the companion path ------------------------------------------------------

#[test]
fn sql_files_are_listed_as_companion_paths() {
    let source = design(HISTORY_OP, DTO);
    assert_eq!(
        phero_driver::project::ddd_machine_ref_paths(&source),
        vec!["queries/history.sql".to_string()]
    );
}
