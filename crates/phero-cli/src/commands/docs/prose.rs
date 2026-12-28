//! Prose rules: implementation vocabulary (`CM12`), history (`CM13`), and
//! terminology (`CM14`). They never read code as prose.

use std::collections::BTreeSet;
use std::path::Path;

use super::glossary::Glossary;
use super::structure::Structure;
use super::Finding;

/// The page lines that are prose: everything outside a fenced region, with
/// markdown link targets and bare URLs masked so a URL cannot masquerade as an
/// abbreviation or a term.
pub(super) fn prose_lines(
    body: &str,
    body_start: usize,
    structure: &Structure,
) -> Vec<(usize, String)> {
    let lines: Vec<&str> = body.split('\n').collect();
    let mut blocked = vec![false; lines.len()];
    for (start, end) in &structure.spans {
        for slot in blocked.iter_mut().take(*end + 1).skip(*start) {
            *slot = true;
        }
    }

    lines
        .iter()
        .enumerate()
        .filter(|(index, _)| !blocked[*index])
        .map(|(index, line)| (body_start + index, mask_links(line)))
        .collect()
}

fn mask_links(line: &str) -> String {
    let mut masked = String::with_capacity(line.len());
    let mut index = 0;
    while index < line.len() {
        if line[index..].starts_with("](") {
            match line[index + 2..].find(')') {
                Some(close) => index += 2 + close + 1,
                None => {
                    masked.push_str(&line[index..]);
                    break;
                }
            }
            continue;
        }
        if line[index..].starts_with("http://") || line[index..].starts_with("https://") {
            while index < line.len() && !line.as_bytes()[index].is_ascii_whitespace() {
                index += 1;
            }
            continue;
        }
        let Some(ch) = line[index..].chars().next() else {
            break;
        };
        masked.push(ch);
        index += ch.len_utf8();
    }
    masked
}

pub(super) fn check_implementation_vocabulary(
    path: &Path,
    prose: &[(usize, String)],
    glossary: &Glossary,
    findings: &mut Vec<Finding>,
) {
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for (line, text) in prose {
        for token in tokens(text) {
            let lower = token.to_ascii_lowercase();
            let is_implementation = glossary.implementation_words.contains(&lower)
                || glossary.implementation_identifiers.contains(token)
                || glossary
                    .implementation_patterns
                    .iter()
                    .any(|prefix| token.starts_with(prefix));
            if is_implementation && reported.insert(lower) {
                findings.push(Finding::new(
                    path,
                    *line,
                    "CM12",
                    format!(
                        "implementation vocabulary `{token}` in a reader-facing page — link to \
                         the engineering reference instead"
                    ),
                ));
            }
        }
    }
}

pub(super) fn check_history(path: &Path, prose: &[(usize, String)], findings: &mut Vec<Finding>) {
    let mut reported = false;
    for (line, text) in prose {
        let has_issue = tokens(text).any(|token| {
            token.len() > 1
                && token.starts_with('#')
                && token[1..].chars().all(|ch| ch.is_ascii_digit())
        }) || text.to_ascii_lowercase().contains("pherolang#");
        if has_issue && !reported {
            findings.push(Finding::new(
                path,
                *line,
                "CM13",
                "issue numbers do not belong in Guide prose; link to an ADR from a \
                 concept page instead",
            ));
            reported = true;
        }
    }
}

pub(super) fn check_terminology(
    path: &Path,
    prose: &[(usize, String)],
    glossary: &Glossary,
    page_type: Option<&str>,
    findings: &mut Vec<Finding>,
) {
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for (line, text) in prose {
        let masked = mask_canonical(text, &glossary.canonical_terms);

        // Aliases may be multi-word, so match them against the whole line.
        for term in &glossary.terms {
            for alias in &term.aliases {
                if find_ascii_ci_word(&masked, alias) && reported.insert(alias.to_ascii_lowercase())
                {
                    findings.push(Finding::new(
                        path,
                        *line,
                        "CM14",
                        format!(
                            "`{alias}` is an alias of `{}` — use the canonical term \
                             (docs/documentation/glossary.yaml)",
                            term.term
                        ),
                    ));
                }
            }
        }

        // An abbreviation must be defined in prose; a code span is a literal
        // (a command, output, or identifier), not an abbreviation use.
        let prose_only = strip_inline_code(&masked);
        for token in tokens(&prose_only) {
            if token.len() < 2 || !token.chars().all(|ch| ch.is_ascii_uppercase()) {
                continue;
            }
            match glossary
                .acronyms
                .iter()
                .find(|acronym| acronym.acronym == token)
            {
                None => {
                    if reported.insert(token.to_ascii_lowercase()) {
                        findings.push(Finding::new(
                            path,
                            *line,
                            "CM14",
                            format!(
                                "abbreviation `{token}` is not defined in \
                                 docs/documentation/glossary.yaml"
                            ),
                        ));
                    }
                }
                Some(acronym) => {
                    let allowed = match acronym.scope.as_str() {
                        "all" => true,
                        "concept" => page_type == Some("concept"),
                        _ => false,
                    };
                    if !allowed && reported.insert(token.to_ascii_lowercase()) {
                        findings.push(Finding::new(
                            path,
                            *line,
                            "CM14",
                            format!(
                                "abbreviation `{token}` has scope `{}` in the glossary and may \
                                 not appear on this page",
                                acronym.scope
                            ),
                        ));
                    }
                }
            }
        }
    }
}

/// Case-insensitive whole-word search for an ASCII needle.
fn find_ascii_ci_word(haystack: &str, needle: &str) -> bool {
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() || needle_bytes.len() > haystack.len() {
        return false;
    }
    let hay = haystack.as_bytes();
    let starts = hay
        .windows(needle_bytes.len())
        .enumerate()
        .filter(|(_, window)| window.eq_ignore_ascii_case(needle_bytes))
        .map(|(index, _)| index);
    for index in starts {
        let before = haystack[..index].chars().next_back();
        let after = haystack[index + needle_bytes.len()..].chars().next();
        if !before.is_some_and(is_word_character) && !after.is_some_and(is_word_character) {
            return true;
        }
    }
    false
}

fn is_word_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '-'
}

/// Blanks out inline code spans, preserving byte positions for line numbers.
fn strip_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_code = false;
    for ch in line.chars() {
        if ch == '`' {
            in_code = !in_code;
            out.push(' ');
        } else if in_code {
            for _ in 0..ch.len_utf8() {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn mask_canonical(text: &str, terms: &[String]) -> String {
    let mut masked = text.to_string();
    for term in terms {
        masked = replace_ascii_ci(&masked, term);
    }
    masked
}

fn replace_ascii_ci(haystack: &str, needle: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let hay = haystack.as_bytes();
    let needle_bytes = needle.as_bytes();
    let mut out = String::with_capacity(haystack.len());
    let mut copied = 0;
    let mut index = 0;
    while index + needle_bytes.len() <= hay.len() {
        if hay[index..index + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes) {
            out.push_str(&haystack[copied..index]);
            out.push(' ');
            copied = index + needle_bytes.len();
            index = copied;
        } else {
            index += 1;
        }
    }
    out.push_str(&haystack[copied..]);
    out
}

fn tokens(line: &str) -> impl Iterator<Item = &str> {
    line.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_' && ch != '#')
        .filter(|token| !token.is_empty())
}
