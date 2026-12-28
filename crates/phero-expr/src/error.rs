//! Expression-language errors and the parse result.

use phero_diagnostics::Rename;

use crate::ast::{Expr, Span};

/// A single error produced while parsing or type-checking an expression.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message} at byte offsets {span}")]
pub struct ExprError {
    /// Human-readable description of the error; semantic errors cite the
    /// governing spec rule (`R1`–`R9`) by number.
    pub message: String,
    /// Byte range the error refers to.
    pub span: Span,
    /// The rename that would fix the error, when an unknown name is a
    /// plausible typo; the message already says it in words.
    pub rename: Option<Rename>,
}

impl ExprError {
    /// Builds an error with the given message and span.
    pub fn new(message: impl Into<String>, span: Span) -> Self {
        ExprError {
            message: message.into(),
            span,
            rename: None,
        }
    }

    /// Suggests the single declared name close to the unknown name
    /// `written`: appends the hint to the message and records the rename.
    pub(crate) fn suggest<'a, I>(mut self, written: &str, declared: I) -> Self
    where
        I: IntoIterator<Item = &'a String>,
    {
        if let Some(to) = phero_diagnostics::did_you_mean_unique(written, declared) {
            self.message.push_str(&format!("; did you mean `{to}`?"));
            self.rename = Some(Rename {
                from: written.to_string(),
                to,
            });
        }
        self
    }
}

/// The outcome of parsing an expression: as much of the tree as could be
/// recovered, plus all errors. Parsing never panics.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseResult {
    /// The recovered expression, or `None` if no expression could be parsed.
    pub ast: Option<Expr>,
    /// All errors encountered while lexing and parsing.
    pub errors: Vec<ExprError>,
}
