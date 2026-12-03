//! Resolved expression types for editor inlay hints (ST7, pherolang#493).
//!
//! Every surface's `when` condition, invariant, and guard is typed through
//! the one shared skeleton in `conditions`. While a host runs a compile
//! inside [`record_expression_types`], that skeleton also records the type
//! of every subexpression it typed, with the subexpression's file span and
//! source text. Outside such a call nothing is recorded and no compile
//! changes: the recorder is a thread-local that is off by default.
//!
//! The span is mapped into the file the condition was sliced from with the
//! surface's own span policy; the host keeps a hint only where its document
//! text at that span equals the recorded `text`, which drops hints from
//! other files of the same compile (a design's fragments and owned cases)
//! and from surfaces whose diagnostics use one fixed span.

use std::cell::RefCell;

use phero_syntax::Span;

/// One typed subexpression of a checked condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionType {
    /// The subexpression's span in the file its condition was sliced from.
    pub span: Span,
    /// The subexpression's source text, exactly as written.
    pub text: String,
    /// Its resolved type, rendered as diagnostics render types.
    pub ty: String,
}

thread_local! {
    static RECORDER: RefCell<Option<Vec<ExpressionType>>> = const { RefCell::new(None) };
}

/// Runs `compile` with the recorder on and returns its result with every
/// subexpression type the compile's condition checks produced, in check
/// order. Nested calls record into the innermost.
pub fn record_expression_types<R>(compile: impl FnOnce() -> R) -> (R, Vec<ExpressionType>) {
    let outer = RECORDER.with(|recorder| recorder.borrow_mut().replace(Vec::new()));
    let result = compile();
    let recorded = RECORDER.with(|recorder| {
        let mut recorder = recorder.borrow_mut();
        let recorded = recorder.take().unwrap_or_default();
        *recorder = outer;
        recorded
    });
    (result, recorded)
}

/// Whether a [`record_expression_types`] call is active on this thread.
pub(crate) fn recording() -> bool {
    RECORDER.with(|recorder| recorder.borrow().is_some())
}

/// Records typed subexpressions (a no-op when not recording).
pub(crate) fn record(types: impl IntoIterator<Item = ExpressionType>) {
    RECORDER.with(|recorder| {
        if let Some(recorded) = recorder.borrow_mut().as_mut() {
            recorded.extend(types);
        }
    });
}

/// Types `ast` with `checker` exactly as [`phero_expr::TypeChecker::type_of`]
/// does, recording its typed subexpressions while a host records: `text` is
/// the source `ast` was parsed from, and `to_file` maps an expression span
/// into the file.
pub(crate) fn type_of(
    checker: &phero_expr::TypeChecker,
    ast: &phero_expr::Expr,
    text: &str,
    to_file: impl Fn(&phero_expr::ast::Span) -> Span,
) -> Result<phero_expr::Ty, Vec<phero_expr::ExprError>> {
    if !recording() {
        return checker.type_of(ast);
    }
    let (typed, types) = checker.subexpression_types(ast);
    record(types.into_iter().filter_map(|(span, ty)| {
        Some(ExpressionType {
            text: text.get(span.start..span.end)?.to_string(),
            span: to_file(&span),
            ty: ty.to_string(),
        })
    }));
    typed
}
