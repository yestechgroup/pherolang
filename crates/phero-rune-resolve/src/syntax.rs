//! The Rune toolchain's syntax entry points over [`phero_syntax::rune`]
//! (RN9, ADR 0012 D2), formerly the staged `sigil-syntax` crate.
//!
//! The lexer, spanned AST and parser live in `phero-syntax`. What lives here
//! is what depends on the semantic model:
//! - [`lower`] / [`lower_expression`]: AST → `phero_rune_model` (phero-syntax
//!   must not depend on the model, and the model stays parser-free);
//! - the all-or-nothing [`parse`] and [`parse_expression_str`] wrappers,
//!   which report through the workspace's one diagnostic record
//!   ([`phero_diagnostics::Diagnostic`]) carrying the registry code
//!   [`phero_diagnostics::E_RUNE_SYNTAX`].
//!
//! Like every multi-file surface, the file a diagnostic belongs to stays
//! **outside** the record: the caller knows which text it parsed.

pub use crate::lower::{lower, lower_expression};
pub use phero_syntax::rune::ast;

use ast::{SourceUnit, SpannedExpr};
use phero_diagnostics::Diagnostic;

/// A Rune syntax diagnostic: the shared record with the registry code as its
/// payload (always present, always [`phero_diagnostics::E_RUNE_SYNTAX`]) and a
/// byte span (always present) into the parsed text.
pub type SyntaxDiagnostic = Diagnostic<&'static str>;

fn syntax_error(error: phero_syntax::ParseError) -> SyntaxDiagnostic {
    Diagnostic::error(error.message, Some(error.span)).with_code(phero_diagnostics::E_RUNE_SYNTAX)
}

/// Parses one `.rosetta` text into its spanned AST plus syntax diagnostics.
///
/// **All or nothing:** the unit is `None` whenever any syntax error occurred,
/// even though [`phero_syntax::rune::parse_rune`] recovers a partial unit.
/// Every caller (resolution, the driver's `import sigil` bridge, the CDM
/// conformance test, `sigil-lsp`) treats `Some` as "parsed, lower it", and
/// lowering a partial file would change which namespaces fail. Partial units
/// are for the phero editor tooling only.
pub fn parse(text: &str) -> (Option<SourceUnit>, Vec<SyntaxDiagnostic>) {
    let result = phero_syntax::rune::parse_rune(text);
    let ast = if result.errors.is_empty() {
        result.ast
    } else {
        None
    };
    (ast, result.errors.into_iter().map(syntax_error).collect())
}

/// Parses one standalone Rune expression (the round-trip property test's
/// entry).
pub fn parse_expression_str(text: &str) -> Result<SpannedExpr, Vec<SyntaxDiagnostic>> {
    phero_syntax::rune::parse_rune_expression(text)
        .map_err(|errors| errors.into_iter().map(syntax_error).collect())
}

/// Converts a byte offset in `text` to a 1-based (line, column) pair.
///
/// Lines are delimited by `\n`. Columns count Unicode scalar values (plain
/// characters), *not* UTF-16 code units as LSP would, and not bytes: the
/// canonical model JSON's `span` coordinates, pinned by the conformance
/// goldens and the oracle comparison.
pub fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &text[..offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
    (line, text[line_start..offset].chars().count() + 1)
}

#[cfg(test)]
mod tests {
    use super::{line_col, parse};

    #[test]
    fn a_file_with_a_syntax_error_has_no_unit() {
        let (unit, diagnostics) = parse(
            "namespace t\ntype Good:\n\tx int (1..1)\ntype Broken\ntype Fine:\n\ty int (1..1)\n",
        );
        assert!(unit.is_none(), "the wrapper stays all-or-nothing");
        assert!(!diagnostics.is_empty());
        assert!(diagnostics
            .iter()
            .all(|d| d.code == Some(phero_diagnostics::E_RUNE_SYNTAX) && d.span.is_some()));
    }

    #[test]
    fn line_col_basic() {
        let text = "hello\nworld\n";
        assert_eq!(line_col(text, 0), (1, 1));
        assert_eq!(line_col(text, 3), (1, 4));
        assert_eq!(line_col(text, 6), (2, 1));
        assert_eq!(line_col(text, 9), (2, 4));
    }

    #[test]
    fn line_col_counts_characters_not_bytes() {
        let text = "héllo\nx";
        assert_eq!(line_col(text, text.find('o').unwrap()), (1, 5));
    }
}
