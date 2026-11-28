//! The `.rosetta` (Rune) formatter (RN17): **line-preserving**.
//!
//! The author's line breaks are kept. The formatter normalizes everything
//! else about a line, and never changes the token sequence: `lex(format(x))`
//! equals `lex(x)`, comments included.
//!
//! # Style
//!
//! - **Indentation** is 4 spaces per level; tabs count as 4 columns and are
//!   replaced.
//!   - A *header line* (one whose first token starts a node) gets its indent
//!     from the syntax:
//!     - the file header (`namespace`, `version`, `import`, configurations)
//!       and element starts are at 0;
//!     - an element's members (attributes, choice options, enum values,
//!       conditions, `inputs:` / `output:`, `alias` / `set` / `add`,
//!       `post-condition`, record features, annotation attributes) are at 4;
//!     - a function's input and output attributes are at 8.
//!   - Every other line inside an element, such as a hand-broken expression,
//!     `then` / `else` or an annotation line, keeps its source indent
//!     *relative to* the nearest preceding header line, rounded up to whole
//!     levels (`6` → `8`), so the author's expression shapes survive.
//!   - An own-line comment takes the indent of the next code line. Inside an
//!     element it also keeps any extra depth it had over that line in the
//!     source (rounded up the same way), so a comment inside an expression
//!     stays inside it. Before a top-level line it sits at that line's
//!     indent.
//! - **Spacing** within a line:
//!   - A run of spaces between two tokens becomes one space.
//!   - No space after `(`, before `)` / `,`, around `.` and `..`, or inside
//!     a `<"…">` definition.
//!   - No space before `:`, except after a namespace name: `namespace a.b :
//!     <"…">` is the CDM style.
//!   - `[ … ]` keeps its inner spacing (collapsed): CDM writes annotations
//!     tight (`[metadata key]`) and inline functions spaced
//!     (`extract [ item -> x ]`).
//!   - Tokens the source wrote touching stay touching (`T+1`, `-1`, `a->b`),
//!     and no space is ever inserted.
//! - **Blank lines:** at most one blank line in a row, none at the start of
//!   the file, and none between an element's header line and its first
//!   member. Blank lines are never inserted.
//! - **Line ends:** trailing whitespace is trimmed, `\r\n` becomes `\n`, and
//!   the file ends with exactly one `\n`.
//! - **Verbatim regions:**
//!   - The inner lines of a multi-line string or block comment are kept
//!     byte-for-byte.
//!   - A region no parsed element covers is kept byte-for-byte, such as an
//!     element RN9 recovery skipped, so a broken file never loses its broken
//!     text.
//!   - A file whose header does not parse is returned unchanged, apart from
//!     the final newline.
//!
//! # Measured against CDM
//!
//! Over the CDM `master` corpus (145 files, the pinned SHA of
//! `scripts/rune/fetch-cdm.sh`), 135 files format byte-for-byte unchanged.
//! The other 10 change only by rules above:
//!
//! - 20 blank lines go, from collapsed runs and blank lines after a header;
//! - 3 lines lose a doubled space before `displayName`;
//! - one file's `\r\n` line ends become `\n`.
//!
//! No line changes indentation. Every file keeps its token sequence and
//! formats to a fixpoint; `cdm_formatting_delta` in
//! `crates/phero-syntax/tests/rune_fmt.rs` re-measures this on every run where
//! the corpus is present.

use crate::rune::ast::{AttributeDef, ConditionDef, Element, SourceUnit};
use crate::rune::lexer::{lex_with_comments, RuneToken};
use crate::rune::parse_rune;
use phero_parser::Span;

use super::FormatError;

const INDENT: usize = 4;

/// Formats a `.rosetta` source text, preserving its line breaks and comments.
///
/// Returns the formatted text ending in exactly one `\n` (empty input formats
/// to empty output), or [`FormatError::Rune`] when the source has a region
/// the Rune lexer cannot tokenize.
pub fn format_rune(source: &str) -> Result<String, FormatError> {
    let tokens = lex_with_comments(source);
    if let Some((_, span)) = tokens
        .iter()
        .find(|(token, _)| matches!(token, RuneToken::Error))
    {
        return Err(FormatError::Rune { offset: span.start });
    }
    if source.trim().is_empty() {
        return Ok(String::new());
    }
    let parsed = parse_rune(source);
    let Some(unit) = parsed.ast else {
        let mut out = source.trim_end_matches(['\n', '\r']).to_string();
        out.push('\n');
        return Ok(out);
    };
    Ok(Layout::new(source, &tokens, &unit).render())
}

/// What a header line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Header {
    /// The file header or an element start.
    Top,
    /// A member, at the given indent.
    Member(usize),
}

/// One source line.
struct Line<'s> {
    /// The raw line text, without its line terminator.
    text: &'s str,
    /// The byte offset where the line starts.
    start: usize,
}

struct Layout<'s, 't> {
    source: &'s str,
    tokens: &'t [(RuneToken<'s>, Span)],
    /// The byte ranges of parsed elements.
    elements: Vec<Span>,
    /// Where the first element starts (the end of the file header).
    header_end: usize,
    /// Member header starts (byte offset) and their indent.
    members: Vec<(usize, usize)>,
}

impl<'s, 't> Layout<'s, 't> {
    fn new(source: &'s str, tokens: &'t [(RuneToken<'s>, Span)], unit: &SourceUnit) -> Self {
        let elements: Vec<Span> = unit.elements.iter().map(Element::span).collect();
        let header_end = elements.first().map_or(source.len(), |span| span.start);
        let mut members = Vec::new();
        for element in &unit.elements {
            collect_members(element, &mut members);
        }
        members.sort_unstable();
        Layout {
            source,
            tokens,
            elements,
            header_end,
            members,
        }
    }

    fn lines(&self) -> Vec<Line<'s>> {
        let mut lines = Vec::new();
        let mut start = 0;
        for piece in self.source.split_inclusive('\n') {
            let text = piece.strip_suffix('\n').unwrap_or(piece);
            let text = text.strip_suffix('\r').unwrap_or(text);
            lines.push(Line { text, start });
            start += piece.len();
        }
        lines
    }

    /// The token that spans `offset` without starting there (a multi-line
    /// string or block comment), if any.
    fn inside_token(&self, offset: usize) -> bool {
        let index = self.tokens.partition_point(|(_, span)| span.start < offset);
        index > 0 && self.tokens[index - 1].1.end > offset
    }

    /// The tokens that start within `[from, to)`.
    fn tokens_between(&self, from: usize, to: usize) -> &'t [(RuneToken<'s>, Span)] {
        let first = self.tokens.partition_point(|(_, span)| span.start < from);
        let last = self.tokens.partition_point(|(_, span)| span.start < to);
        &self.tokens[first..last]
    }

    fn in_element(&self, offset: usize) -> bool {
        self.elements
            .iter()
            .any(|span| span.start <= offset && offset < span.end.max(span.start + 1))
    }

    fn element_starts_at(&self, offset: usize) -> bool {
        self.elements.iter().any(|span| span.start == offset)
    }

    fn header_of(
        &self,
        first: usize,
        first_token: &RuneToken<'_>,
        next: Option<&RuneToken<'_>>,
    ) -> Option<Header> {
        if self.element_starts_at(first) {
            return Some(Header::Top);
        }
        // The file header: `namespace`, `version`, `scope`, imports and
        // configurations, all before the first element.
        if first < self.header_end
            && matches!(
                first_token,
                RuneToken::Ident((
                    "namespace"
                        | "override"
                        | "version"
                        | "scope"
                        | "import"
                        | "isEvent"
                        | "isProduct",
                    false
                ))
            )
        {
            return Some(Header::Top);
        }
        if let Ok(index) = self
            .members
            .binary_search_by_key(&first, |(start, _)| *start)
        {
            return Some(Header::Member(self.members[index].1));
        }
        // `inputs:` / `output:` carry no span of their own.
        if let (
            RuneToken::Ident((word @ ("inputs" | "output"), false)),
            Some(RuneToken::Punct(":")),
        ) = (first_token, next)
        {
            let _ = word;
            return Some(Header::Member(INDENT));
        }
        None
    }

    fn render(&self) -> String {
        let lines = self.lines();
        // Pass 1: classify and render the code text of each line.
        enum Kind {
            Blank,
            /// Kept byte-for-byte (inner line of a multi-line token, or junk).
            Verbatim,
            /// A comment-only line, re-indented to the next code line.
            Comment,
            /// A code line with its computed indent.
            Code,
        }
        struct Out {
            kind: Kind,
            /// The new indent; for a comment line, its source indent until
            /// pass 2 places it.
            indent: usize,
            /// A code line's source indent.
            original: usize,
            body: String,
            header: bool,
        }
        let mut out: Vec<Out> = Vec::with_capacity(lines.len());
        // The current header line: (original indent, new indent).
        let mut anchor: (usize, usize) = (0, 0);
        // Whether the current anchor is a file-header line (`namespace` …),
        // whose continuation lines (a definition, a scope) are not junk.
        let mut anchor_is_file_header = false;
        for (index, line) in lines.iter().enumerate() {
            let line_end = lines
                .get(index + 1)
                .map_or(self.source.len(), |next| next.start);
            if line.text.trim().is_empty() && !self.inside_token(line.start) {
                out.push(Out {
                    kind: Kind::Blank,
                    indent: 0,
                    original: 0,
                    body: String::new(),
                    header: false,
                });
                continue;
            }
            if self.inside_token(line.start) {
                out.push(Out {
                    kind: Kind::Verbatim,
                    indent: 0,
                    original: 0,
                    body: line.text.to_string(),
                    header: false,
                });
                continue;
            }
            let tokens = self.tokens_between(line.start, line_end);
            let Some((first_token, first_span)) = tokens.first() else {
                out.push(Out {
                    kind: Kind::Verbatim,
                    indent: 0,
                    original: 0,
                    body: line.text.to_string(),
                    header: false,
                });
                continue;
            };
            let first = first_span.start;
            let original = columns(&line.text[..first - line.start]);
            let body = self.render_tokens(tokens, line_end);
            if first_token.is_comment() {
                out.push(Out {
                    kind: Kind::Comment,
                    indent: original,
                    original,
                    body,
                    header: false,
                });
                continue;
            }
            let next = tokens
                .iter()
                .skip(1)
                .find(|(token, _)| !token.is_comment())
                .map(|(token, _)| token);
            let header = self.header_of(first, first_token, next);
            // A file-header continuation (a definition, a scope) is not junk,
            // but a line that starts a Rune element there is: it is an element
            // recovery skipped before the first parsed one.
            let starts_element = matches!(
                first_token,
                RuneToken::Ident((word, false))
                    if crate::words::RUNE_ELEMENT_WORDS.contains(word)
                        || *word == "reporting"
                        || *word == "eligibility"
            );
            if starts_element && first < self.header_end && !self.element_starts_at(first) {
                anchor_is_file_header = false;
            }
            let in_file_header =
                first < self.header_end && anchor_is_file_header && !starts_element;
            if header.is_none() && !in_file_header && !self.in_element(first) {
                // Junk ends the file header: what follows it, up to the next
                // parsed element, is junk too.
                anchor_is_file_header = false;
                // Junk: a region no parsed element covers.
                out.push(Out {
                    kind: Kind::Verbatim,
                    indent: 0,
                    original: 0,
                    body: line.text.trim_end().to_string(),
                    header: false,
                });
                continue;
            }
            let (indent, header) = match header {
                Some(Header::Top) => {
                    anchor = (original, 0);
                    anchor_is_file_header = first < self.header_end;
                    (0, true)
                }
                Some(Header::Member(indent)) => {
                    anchor = (original, indent);
                    anchor_is_file_header = false;
                    (indent, false)
                }
                None => (anchor.1 + level(original.saturating_sub(anchor.0)), false),
            };
            out.push(Out {
                kind: Kind::Code,
                indent,
                original,
                body,
                header,
            });
        }

        // Pass 2: an own-line comment is placed relative to the next code
        // line: at its indent, plus any extra depth the comment had over it
        // in the source (a comment inside an expression stays inside).
        // Before a top-level line (the file header or an element), a comment
        // sits at that line's indent exactly.
        let (mut next_indent, mut next_original, mut next_top) = (0, 0, true);
        for line in out.iter_mut().rev() {
            match line.kind {
                Kind::Code => {
                    (next_indent, next_original, next_top) =
                        (line.indent, line.original, line.header);
                }
                Kind::Comment => {
                    line.indent = if next_top {
                        next_indent
                    } else {
                        next_indent + level(line.indent.saturating_sub(next_original))
                    };
                }
                Kind::Blank | Kind::Verbatim => {}
            }
        }

        // Pass 3: emit, collapsing blank runs.
        let mut text = String::with_capacity(self.source.len());
        let mut pending_blank = false;
        let mut after_element_header = false;
        let mut started = false;
        for line in &out {
            match line.kind {
                Kind::Blank => {
                    pending_blank = started && !after_element_header;
                    continue;
                }
                Kind::Verbatim => {
                    if pending_blank {
                        text.push('\n');
                    }
                    text.push_str(&line.body);
                }
                Kind::Comment | Kind::Code => {
                    if pending_blank {
                        text.push('\n');
                    }
                    text.push_str(&" ".repeat(line.indent));
                    text.push_str(&line.body);
                }
            }
            text.push('\n');
            pending_blank = false;
            started = true;
            after_element_header = matches!(line.kind, Kind::Code)
                && line.header
                && line.indent == 0
                && line.body.trim_end().ends_with(':');
            if matches!(line.kind, Kind::Comment) {
                after_element_header = false;
            }
        }
        while text.ends_with("\n\n") {
            text.pop();
        }
        text
    }

    /// One line's tokens, joined by the spacing rules. A token that runs past
    /// the line (a multi-line string or block comment) is cut at the line end.
    fn render_tokens(&self, tokens: &[(RuneToken<'s>, Span)], line_end: usize) -> String {
        // `[ … ]` keeps its inner spacing as written (collapsed): annotations
        // are tight (`[metadata key]`) and inline functions spaced
        // (`extract [ item -> x ]`) in the CDM style.
        let mut body = String::new();
        for (index, (token, span)) in tokens.iter().enumerate() {
            if index > 0 {
                let (previous, previous_span) = &tokens[index - 1];
                let gap = &self.source[previous_span.end..span.start];
                if !gap.is_empty() && !tight(tokens, index, previous, token) {
                    body.push(' ');
                }
            }
            let end = span.end.min(line_end);
            let piece = &self.source[span.start..end];
            if span.end > line_end {
                // A multi-line string or block comment continues on the next
                // line: its first-line bytes are token text, kept verbatim,
                // trailing spaces included.
                let piece = piece.strip_suffix('\n').unwrap_or(piece);
                body.push_str(piece.strip_suffix('\r').unwrap_or(piece));
                return body;
            }
            body.push_str(piece);
        }
        body.trim_end().to_string()
    }
}

/// Whether the whitespace between `previous` and `token` (at `index`) is
/// dropped. Only punctuation sides are tightened, so the lexer can never read
/// the joined text as different tokens.
fn tight(
    tokens: &[(RuneToken<'_>, Span)],
    index: usize,
    previous: &RuneToken<'_>,
    token: &RuneToken<'_>,
) -> bool {
    if token.is_comment() || previous.is_comment() {
        return false;
    }
    if matches!(previous, RuneToken::Punct("(" | "." | ".."))
        || matches!(token, RuneToken::Punct(")" | "," | "." | ".."))
    {
        return true;
    }
    // `x :` tightens, except after a namespace name (`namespace a.b : <"…">`,
    // the CDM style), which is the only `:` that follows a qualified name
    // segment on a header line.
    if matches!(token, RuneToken::Punct(":")) {
        return !tokens[..index]
            .iter()
            .any(|(token, _)| matches!(token, RuneToken::Ident(("namespace", false))));
    }
    // A `<"…">` definition.
    let is_definition_open = |at: usize| {
        matches!(tokens.get(at), Some((RuneToken::Punct("<"), _)))
            && matches!(tokens.get(at + 1), Some((RuneToken::Str(_), _)))
            && matches!(tokens.get(at + 2), Some((RuneToken::Punct(">"), _)))
    };
    if matches!(token, RuneToken::Str(_)) && index >= 1 && is_definition_open(index - 1) {
        return true;
    }
    if matches!(token, RuneToken::Punct(">")) && index >= 2 && is_definition_open(index - 2) {
        return true;
    }
    false
}

/// An extra source indent rounded up to whole levels (`6` → `8`), so an odd
/// hand indent canonicalizes and a 4-space-aligned one is kept.
fn level(extra: usize) -> usize {
    extra.div_ceil(INDENT) * INDENT
}

/// The display width of a run of leading whitespace (a tab is 4 columns).
fn columns(leading: &str) -> usize {
    leading
        .chars()
        .map(|char| if char == '\t' { INDENT } else { 1 })
        .sum()
}

/// Every member header in an element, as (start offset, indent).
fn collect_members(element: &Element, out: &mut Vec<(usize, usize)>) {
    let attribute = |attribute: &AttributeDef, indent: usize, out: &mut Vec<(usize, usize)>| {
        out.push((attribute.span.start, indent));
    };
    let condition = |condition: &ConditionDef, out: &mut Vec<(usize, usize)>| {
        out.push((condition.span.start, INDENT));
    };
    match element {
        Element::Data(data) | Element::Choice(data) => {
            for member in &data.attributes {
                attribute(member, INDENT, out);
            }
            for member in &data.conditions {
                condition(member, out);
            }
        }
        Element::Enumeration(enumeration) => {
            for value in &enumeration.values {
                out.push((value.span.start, INDENT));
            }
        }
        Element::Annotation(annotation) => {
            for member in &annotation.attributes {
                attribute(member, INDENT, out);
            }
        }
        Element::TypeAlias(alias) => {
            for member in &alias.conditions {
                condition(member, out);
            }
        }
        Element::RecordType(record) => {
            for feature in &record.features {
                out.push((feature.span.start, INDENT));
            }
        }
        Element::Function(function) => {
            for input in &function.inputs {
                attribute(input, 2 * INDENT, out);
            }
            if let Some(output) = &function.output {
                attribute(output, 2 * INDENT, out);
            }
            for shortcut in &function.shortcuts {
                out.push((shortcut.span.start, INDENT));
            }
            for member in &function.conditions {
                condition(member, out);
            }
            for operation in &function.operations {
                out.push((operation.span.start, INDENT));
            }
            for member in &function.post_conditions {
                condition(member, out);
            }
        }
        Element::BasicType(_)
        | Element::LibraryFunction(_)
        | Element::Rule(_)
        | Element::Report(_)
        | Element::RuleSource(_)
        | Element::Schema(_)
        | Element::Body(_)
        | Element::Corpus(_)
        | Element::Segment(_)
        | Element::MetaType(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(source: &str) -> String {
        format_rune(source).expect("formats")
    }

    #[test]
    fn indentation_comes_from_the_syntax() {
        let source = "namespace a\n\ntype A:\n\t  x int (1..1)\n          y string (0..1)\n";
        assert_eq!(
            fmt(source),
            "namespace a\n\ntype A:\n    x int (1..1)\n    y string (0..1)\n"
        );
    }

    #[test]
    fn continuation_lines_keep_their_offset() {
        let source = "namespace a\n\ntype A:\n  x int (1..1)\n\n  condition C:\n      if x exists\n      then x > 0\n";
        assert_eq!(
            fmt(source),
            "namespace a\n\ntype A:\n    x int (1..1)\n\n    condition C:\n        if x exists\n        then x > 0\n"
        );
    }

    #[test]
    fn spacing_is_normalized_around_punctuation_only() {
        let source = "namespace a\n\ntype A :   <  \"doc\" >\n    x   int ( 1 .. 1 )   <\"x\">\n";
        assert_eq!(
            fmt(source),
            "namespace a\n\ntype A: <\"doc\">\n    x int (1..1) <\"x\">\n"
        );
    }

    #[test]
    fn blank_lines_collapse_and_are_never_inserted() {
        let source =
            "\n\nnamespace a\ntype A:\n\n    x int (1..1)\n\n\n\ntype B:\n    y int (1..1)\n\n\n";
        assert_eq!(
            fmt(source),
            "namespace a\ntype A:\n    x int (1..1)\n\ntype B:\n    y int (1..1)\n"
        );
    }

    #[test]
    fn comments_follow_the_next_code_line() {
        // A comment shallower than its line rises to it; one deeper keeps its
        // extra depth (a comment inside an expression stays inside).
        let source = "namespace a\n\ntype A:\n// the x\n  x int (1..1) // trailing\n\n  condition C:\n      // inside\n      x exists\n";
        assert_eq!(
            fmt(source),
            "namespace a\n\ntype A:\n    // the x\n    x int (1..1) // trailing\n\n    condition C:\n        // inside\n        x exists\n"
        );
    }

    #[test]
    fn function_inputs_sit_one_level_deeper() {
        let source =
            "namespace a\n\nfunc F:\ninputs:\nx int (1..1)\noutput:\nr int (1..1)\nset r:\nx\n";
        assert_eq!(
            fmt(source),
            "namespace a\n\nfunc F:\n    inputs:\n        x int (1..1)\n    output:\n        r int (1..1)\n    set r:\n    x\n"
        );
    }

    #[test]
    fn a_broken_element_keeps_its_bytes() {
        let source = "namespace a\n\ntype   Broken\n   y int (1..1)\n\ntype A:\n  x int (1..1)\n";
        let formatted = fmt(source);
        assert!(
            formatted.contains("type   Broken\n   y int (1..1)\n"),
            "{formatted}"
        );
        assert!(
            formatted.ends_with("type A:\n    x int (1..1)\n"),
            "{formatted}"
        );
    }

    #[test]
    fn an_unlexable_source_is_an_error() {
        assert!(matches!(
            format_rune("namespace a\ntype A: #\n"),
            Err(FormatError::Rune { .. })
        ));
    }

    #[test]
    fn empty_input_formats_to_empty_output() {
        assert_eq!(fmt(""), "");
        assert_eq!(fmt("\n\n"), "");
    }
}
