//! The Rune formatter's contract (RN17): `format_rune` keeps the token
//! sequence, is idempotent, and is close to a no-op on the CDM corpus.

use std::path::{Path, PathBuf};

use phero_syntax::fmt::format_rune;
use phero_syntax::rune::lexer::{lex_with_comments, RuneToken};
use proptest::prelude::*;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn rosetta_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rosetta_files(&path, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "rosetta")
        {
            out.push(path);
        }
    }
}

/// Every committed `.rosetta` file: the Rune fixtures, the conformance pairs
/// and the examples (the CDM corpus has its own test).
fn committed_files() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut files = Vec::new();
    for dir in ["tests/rune", "tests/conformance", "examples"] {
        rosetta_files(&root.join(dir), &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "no .rosetta files found");
    files
}

/// The token sequence, whitespace excluded: kinds and texts, comments
/// included.
fn token_texts(source: &str) -> Vec<String> {
    lex_with_comments(source)
        .into_iter()
        .map(|(token, span)| match token {
            // A block comment's inner lines are kept verbatim, but compare
            // its text anyway: the formatter must not touch it.
            RuneToken::BlockComment(_) | RuneToken::LineComment(_) => {
                format!("comment:{}", source[span.start..span.end].trim_end())
            }
            other => format!("{other:?}"),
        })
        .collect()
}

fn assert_contract(name: &str, source: &str) {
    let Ok(formatted) = format_rune(source) else {
        // An unlexable fixture (a negative lexer case) is refused, never
        // rewritten.
        assert!(
            lex_with_comments(source)
                .iter()
                .any(|(token, _)| matches!(token, RuneToken::Error)),
            "{name}: refused without a lex error"
        );
        return;
    };
    let (after, before) = (token_texts(&formatted), token_texts(source));
    if after != before {
        let at = after
            .iter()
            .zip(&before)
            .position(|(a, b)| a != b)
            .unwrap_or(after.len().min(before.len()));
        panic!(
            "{name}: the token sequence changed at token {at}: formatted {:?} vs source {:?}",
            &after[at.saturating_sub(2)..(at + 3).min(after.len())],
            &before[at.saturating_sub(2)..(at + 3).min(before.len())]
        );
    }
    let again = format_rune(&formatted).expect("formatted output lexes");
    assert_eq!(again, formatted, "{name}: not idempotent");
}

#[test]
fn every_committed_rosetta_file_keeps_its_tokens_and_is_a_fixpoint() {
    for path in committed_files() {
        let source = std::fs::read_to_string(&path).expect("read fixture");
        assert_contract(&path.display().to_string(), &source);
    }
}

/// The CDM delta (the RN17 acceptance criterion): every corpus file keeps its
/// tokens and formats to a fixpoint, and the measured change is printed for
/// the record. Skips when the corpus is absent (`scripts/rune/fetch-cdm.sh`).
#[test]
fn cdm_formatting_delta() {
    let corpus = std::env::var("SIGIL_CDM_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| workspace_root().join("target/cdm-corpus"))
        .join("master/rosetta-source/src/main/rosetta");
    let mut files = Vec::new();
    rosetta_files(&corpus, &mut files);
    if files.is_empty() {
        eprintln!(
            "cdm_formatting_delta: corpus absent at {}; skipping",
            corpus.display()
        );
        return;
    }
    files.sort();
    let (mut unchanged, mut changed_lines, mut total_lines) = (0usize, 0usize, 0usize);
    let (mut trailing, mut blank, mut indent, mut spacing) = (0usize, 0usize, 0usize, 0usize);
    for path in &files {
        let source = std::fs::read_to_string(path).expect("read corpus file");
        assert_contract(&path.display().to_string(), &source);
        let formatted = format_rune(&source).expect("corpus formats");
        if let Ok(dump) = std::env::var("RUNE_FMT_DUMP") {
            let target = Path::new(&dump).join(path.file_name().unwrap());
            std::fs::create_dir_all(&dump).unwrap();
            std::fs::write(target, &formatted).unwrap();
        }
        total_lines += source.lines().count();
        if formatted == source {
            unchanged += 1;
            continue;
        }
        let before: Vec<&str> = source.lines().collect();
        let after: Vec<&str> = formatted.lines().collect();
        // Blank-line collapses shift line numbers; compare non-blank lines.
        let before_code: Vec<&str> = before
            .iter()
            .copied()
            .filter(|l| !l.trim().is_empty())
            .collect();
        let after_code: Vec<&str> = after
            .iter()
            .copied()
            .filter(|l| !l.trim().is_empty())
            .collect();
        blank += before.len().saturating_sub(after.len());
        for (old, new) in before_code.iter().zip(&after_code) {
            if old == new {
                continue;
            }
            changed_lines += 1;
            if old.trim_end() == *new {
                trailing += 1;
            } else if old.trim_start() == new.trim_start() {
                indent += 1;
            } else {
                spacing += 1;
            }
        }
    }
    eprintln!(
        "cdm_formatting_delta: {} files, {unchanged} unchanged; {total_lines} lines, \
         {changed_lines} changed (trailing whitespace {trailing}, indentation {indent}, \
         spacing {spacing}), {blank} blank lines removed",
        files.len()
    );
}

/// Whitespace-perturbed copies of real fixtures format back to one fixpoint
/// with the same tokens: indentation, spacing, tabs, blank runs and trailing
/// whitespace are all the formatter's to decide.
fn perturb(source: &str, choices: &[u8]) -> String {
    let tokens = lex_with_comments(source);
    let mut out = String::new();
    let mut cursor = 0;
    for (index, (_, span)) in tokens.iter().enumerate() {
        let gap = &source[cursor..span.start];
        let choice = choices
            .get(index % choices.len().max(1))
            .copied()
            .unwrap_or(0);
        if gap.is_empty() {
            // Touching tokens stay touching (`T+1`, `-1`).
        } else if gap.contains('\n') {
            let newlines = gap.matches('\n').count();
            let extra = usize::from(choice % 3 == 0);
            out.push_str(&"  \n".repeat(newlines + extra));
            out.push_str(match choice % 4 {
                0 => "",
                1 => "\t",
                2 => "      ",
                _ => "  ",
            });
        } else {
            out.push_str(if choice % 2 == 0 { " " } else { "   " });
        }
        out.push_str(&source[span.start..span.end]);
        cursor = span.end;
    }
    out.push_str(&source[cursor..]);
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn perturbed_whitespace_keeps_tokens_and_reaches_a_fixpoint(
        file in 0usize..1000,
        choices in proptest::collection::vec(any::<u8>(), 1..32),
    ) {
        let files = committed_files();
        let path = &files[file % files.len()];
        let source = std::fs::read_to_string(path).expect("read fixture");
        if format_rune(&source).is_err() {
            return Ok(());
        }
        let perturbed = perturb(&source, &choices);
        let formatted = format_rune(&perturbed).expect("perturbed source lexes");
        prop_assert_eq!(token_texts(&formatted), token_texts(&source));
        prop_assert_eq!(format_rune(&formatted).expect("lexes"), formatted.clone());
    }
}

/// The canonical fixture is already in the canonical layout.
#[test]
fn the_canonical_fixture_is_formatted() {
    let path = workspace_root().join("tests/rune/fmt/canonical.rosetta");
    let source = std::fs::read_to_string(&path).expect("read the canonical fixture");
    assert_eq!(format_rune(&source).expect("formats"), source);
    let parsed = phero_syntax::rune::parse_rune(&source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
}
