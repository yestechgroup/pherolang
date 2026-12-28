//! Name-suggestion policies: the two did-you-mean helpers shared by every
//! surface, plus the one Levenshtein implementation beneath them.
//!
//! Two policies exist on purpose, because their call sites define a
//! plausible typo differently — the driver's resolver-standard diagnostics
//! want the *closest* declared name (a case-variant spelling or a typo
//! within an adaptive budget), while the expression checker's
//! unknown-function hint wants *exactly one* indexed name within a fixed
//! budget (several near-misses would make the hint a guess). Each surface
//! maps to the policy it had before the hoist: phero-driver's rule 10/17
//! capability and decision joins to [`did_you_mean_adaptive`], phero-expr's
//! unknown-function hint to [`did_you_mean_unique`].

use std::collections::BTreeSet;

use phero_parser::Span;

/// A suggested correction: the unknown name as the author wrote it and the
/// declared name it probably meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    /// The unknown name, as written.
    pub from: String,
    /// The declared name to write instead.
    pub to: String,
}

impl Rename {
    /// The rename to the declared name closest to `written`, under the
    /// [`did_you_mean_adaptive`] policy; `None` when nothing is close.
    pub fn closest<I>(written: &str, declared: I) -> Option<Self>
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        let declared: BTreeSet<String> = declared
            .into_iter()
            .map(|name| name.as_ref().to_string())
            .filter(|name| name != written && !name.is_empty())
            .collect();
        did_you_mean_adaptive(written, &declared).map(|to| Rename {
            from: written.to_string(),
            to,
        })
    }

    /// Where `source` spells the unknown name within `span`: the one
    /// whole-word occurrence. A diagnostic may cover the whole declaration
    /// that holds the name, so the name is looked up inside it. `None` when
    /// it is absent (the text moved on) or occurs more than once (which one
    /// is wrong is a guess), and then there is no edit to offer.
    pub fn edit_span(&self, source: &str, span: Span) -> Option<Span> {
        let text = source.get(span.start..span.end)?;
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut found = text.match_indices(self.from.as_str()).filter(|(at, name)| {
            !text[..*at].ends_with(word) && !text[at + name.len()..].starts_with(word)
        });
        let (at, name) = found.next()?;
        if name.is_empty() || found.next().is_some() {
            return None;
        }
        let start = span.start + at;
        Some((start..start + name.len()).into())
    }
}

/// Suggests the closest declared name for an unknown one, or `None` when
/// nothing is close enough to be a plausible typo — the did-you-mean
/// policy behind the resolver-standard diagnostics (issue pherolang#128,
/// hoisted from phero-driver's `diagnostic.rs` by pherolang#166).
///
/// Resolution order:
///
/// 1. a case-variant match (ASCII-case-insensitive equality) wins
///    outright — the author spelled the right name in the wrong case;
/// 2. otherwise the candidate with the smallest Levenshtein distance
///    (over `char`s) wins, provided the distance is within budget —
///    `max(2, name_chars / 3)` edits, and always fewer than half the name
///    (`Lot` is not a typo of `int`);
/// 3. ties break alphabetically (candidates arrive in `BTreeSet` order
///    and only a strictly smaller distance replaces the best).
///
/// An empty candidate set yields `None` by construction.
pub fn did_you_mean_adaptive(name: &str, declared: &BTreeSet<String>) -> Option<String> {
    if let Some(case_variant) = declared
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(name))
    {
        return Some(case_variant.clone());
    }
    let length = name.chars().count();
    let budget = std::cmp::max(2, length / 3).min(plausible_edits(length));
    let mut best: Option<(usize, &String)> = None;
    for candidate in declared {
        let distance = levenshtein(name, candidate);
        if distance <= budget && best.is_none_or(|(best, _)| distance < best) {
            best = Some((distance, candidate));
        }
    }
    best.map(|(_, candidate)| candidate.clone())
}

/// The single indexed name within Levenshtein distance 2 of `requested`
/// (case-sensitive), or `None` when zero or several names qualify, or when
/// the one that does is too different for so short a name — the
/// unique-candidate policy behind the expression checker's
/// unknown-function hint (hoisted from phero-expr's checker by
/// pherolang#166). Ambiguity defeats the hint: with two near-misses the
/// checker cannot know which one the author meant, so it says nothing.
pub fn did_you_mean_unique<'a, I>(requested: &str, indexed: I) -> Option<String>
where
    I: IntoIterator<Item = &'a String>,
{
    let mut candidates = indexed
        .into_iter()
        .filter(|name| levenshtein(requested, name) <= 2)
        .map(|name| name.as_str());
    let first = candidates.next()?;
    let plausible = levenshtein(requested, first) <= plausible_edits(requested.chars().count());
    (candidates.next().is_none() && plausible).then(|| first.to_string())
}

/// The most edits a typo of a `length`-character name plausibly holds: fewer
/// than half its characters (one for a two-character name). Beyond that the
/// names share letters by chance, like `cors` and `port`.
fn plausible_edits(length: usize) -> usize {
    match length {
        0 | 1 => 0,
        _ => ((length - 1) / 2).max(1),
    }
}

/// The Levenshtein edit distance between two strings, over `char`s (one
/// insertion, deletion, or substitution per edit; no transposition).
/// Plain two-row DP — suggestion candidates are short names, so no
/// bandwidth optimization.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, a_char) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, b_char) in b.iter().enumerate() {
            let cost = usize::from(a_char != b_char);
            current.push(usize::min(
                usize::min(previous[j + 1] + 1, current[j] + 1),
                previous[j] + cost,
            ));
        }
        previous = current;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_name_is_not_a_typo_of_an_unrelated_one() {
        assert_eq!(Rename::closest("Lot", ["int", "long"]), None);
        assert_eq!(Rename::closest("cors", ["port", "runtime"]), None);
        assert_eq!(did_you_mean_unique("cors", &["port".to_string()]), None);
        assert_eq!(
            Rename::closest("Strng", ["String", "short"]).map(|rename| rename.to),
            Some("String".to_string())
        );
    }

    #[test]
    fn the_edit_is_the_one_whole_word_inside_the_span() {
        let rename = Rename::closest("tickt", ["ticket"]).expect("a typo");
        let edit = |source: &str, start: usize, end: usize| {
            rename
                .edit_span(source, (start..end).into())
                .map(|span| (span.start, span.end))
        };
        assert_eq!(edit("tickt", 0, 5), Some((0, 5)));
        assert_eq!(edit("on x.tickt;", 0, 11), Some((5, 10)));
        // Part of a longer word, already fixed, ambiguous, or out of range.
        assert_eq!(edit("tickts", 0, 6), None);
        assert_eq!(edit("ticket", 0, 6), None);
        assert_eq!(edit("tickt = tickt", 0, 13), None);
        assert_eq!(edit("tickt", 0, 50), None);
        assert_eq!(edit("é tickt", 1, 8), None);
    }
}
