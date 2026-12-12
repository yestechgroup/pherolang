//! Diagnostic explanations in hover (ST7, pherolang#493): hovering a coded
//! diagnostic shows its `pherolang explain` entry from the central
//! `phero-diagnostics` registry — the title, severity, meaning, fix, and
//! documentation link — under whatever hover the position has.
//!
//! The diagnostics are the ones last published for the document, so the
//! explanation always matches what the editor underlines.

use tower_lsp_server::ls_types::{
    Diagnostic, Hover, HoverContents, MarkupContent, MarkupKind, NumberOrString, Position, Range,
};

/// Whether `position` lies in `range`: start-inclusive, end-exclusive, and
/// a zero-width range covers its own position.
fn covers(range: &Range, position: Position) -> bool {
    let at_or_after_start =
        (position.line, position.character) >= (range.start.line, range.start.character);
    let before_end = (position.line, position.character) < (range.end.line, range.end.character);
    at_or_after_start && (before_end || range.start == range.end && range.start == position)
}

/// The registry entry rendered as hover markdown, exactly the fields
/// `pherolang explain <code>` prints.
pub(crate) fn entry_markdown(entry: &phero_diagnostics::Entry) -> String {
    format!(
        "**{code}** · {severity} · {title}\n\n{meaning}\n\n**Fix:** {fix}\n\n`pherolang explain {code}` · [docs]({url})",
        code = entry.code,
        severity = entry.severity.as_str(),
        title = entry.title,
        meaning = entry.meaning,
        fix = entry.fix,
        url = entry.docs_url(),
    )
}

/// The explanations of every registered code among the diagnostics whose
/// range covers `position`, each code once, in publish order. `None` when
/// nothing coded is under the cursor.
pub(super) fn explanations(diagnostics: &[Diagnostic], position: Position) -> Option<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut sections = Vec::new();
    for diagnostic in diagnostics {
        if !covers(&diagnostic.range, position) {
            continue;
        }
        let Some(NumberOrString::String(code)) = &diagnostic.code else {
            continue;
        };
        if seen.contains(&code.as_str()) {
            continue;
        }
        seen.push(code);
        if let Some(entry) = phero_diagnostics::lookup(code) {
            sections.push(entry_markdown(entry));
        }
    }
    (!sections.is_empty()).then(|| sections.join("\n\n---\n\n"))
}

/// `hover` with the explanations appended after a rule, or a hover of the
/// explanations alone when the position had none.
pub(super) fn with_explanations(
    hover: Option<Hover>,
    explanations: Option<String>,
) -> Option<Hover> {
    let Some(explanations) = explanations else {
        return hover;
    };
    match hover {
        Some(Hover {
            contents: HoverContents::Markup(mut markup),
            range,
        }) => {
            markup.value.push_str("\n\n---\n\n");
            markup.value.push_str(&explanations);
            Some(Hover {
                contents: HoverContents::Markup(markup),
                range,
            })
        }
        // Every hover this server renders is markup; anything else is left
        // exactly as it was.
        Some(other) => Some(other),
        None => Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: explanations,
            }),
            range: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnostic(code: &str, start: (u32, u32), end: (u32, u32)) -> Diagnostic {
        Diagnostic {
            range: Range::new(Position::new(start.0, start.1), Position::new(end.0, end.1)),
            code: Some(NumberOrString::String(code.to_string())),
            message: "m".into(),
            ..Diagnostic::default()
        }
    }

    #[test]
    fn a_registered_code_under_the_cursor_is_explained_once() {
        let entry = phero_diagnostics::all()[0];
        let diagnostics = [
            diagnostic(entry.code, (1, 2), (1, 8)),
            diagnostic(entry.code, (1, 0), (1, 9)),
        ];
        let text = explanations(&diagnostics, Position::new(1, 4)).expect("explained");
        assert_eq!(text, entry_markdown(&entry));
        assert!(text.contains(entry.meaning) && text.contains(entry.fix));
        assert!(text.contains(&entry.docs_url()));
        // Outside every range, and at the exclusive end, nothing is explained.
        assert_eq!(explanations(&diagnostics, Position::new(1, 9)), None);
        assert_eq!(explanations(&diagnostics, Position::new(2, 0)), None);
    }

    #[test]
    fn an_unregistered_or_uncoded_diagnostic_is_not_explained() {
        let mut uncoded = diagnostic("x", (0, 0), (0, 5));
        uncoded.code = None;
        let diagnostics = [diagnostic("NOPE9999", (0, 0), (0, 5)), uncoded];
        assert_eq!(explanations(&diagnostics, Position::new(0, 1)), None);
    }

    #[test]
    fn a_zero_width_range_covers_its_own_position() {
        let entry = phero_diagnostics::all()[0];
        let diagnostics = [diagnostic(entry.code, (3, 4), (3, 4))];
        assert!(explanations(&diagnostics, Position::new(3, 4)).is_some());
        assert!(explanations(&diagnostics, Position::new(3, 5)).is_none());
    }
}
