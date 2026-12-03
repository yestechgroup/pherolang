//! Generated Monarch tokenizers for the Monaco editor (ADR 0015, ST4).
//!
//! Phero Lang Studio runs Monaco, which tokenizes with Monarch rather than
//! TextMate. Like the TextMate grammars in [`crate::grammar`], every rule here
//! is derived from [`crate::metadata`] and the surface's lexer family — there
//! is no second vocabulary (ADR 0003 D1/D5), and the committed files are
//! byte-checked by [`crate::grammar::check_grammars`].
//!
//! # Lexical only
//!
//! A Monarch tokenizer is the editor's *first paint*: it colours the lexical
//! layer before the language server answers, and the server's semantic tokens
//! refine everything above it. A Monarch rule is matched at the current
//! position, so `^` cannot anchor a rule to the start of a line; the
//! TextMate grammar's line-start contextual-word and declaration-name rules
//! therefore have no Monarch counterpart. Contextual words and declaration
//! names stay identifiers until the semantic tokens arrive — the compiler,
//! not a guess, decides them.
//!
//! # Token names
//!
//! Token names are the standard LSP semantic-token types the server
//! advertises ([`crate::metadata::lsp_token_type`]), refined by a dotted
//! modifier (`type.defaultLibrary`, `comment.documentation`), so one Monaco
//! theme rule colours a token whether Monarch or the semantic tokens produced
//! it. Two classes have no LSP type: punctuation is Monaco's `delimiter`, and
//! an escape is `string.escape`. Monaco appends `tokenPostfix` (`.mox`, …) to
//! every token, and theme rules match by prefix.

use std::collections::BTreeMap;

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use crate::class::{HighlightClass, HighlightModifier};
use crate::grammar::{GENERATED_HEADER, GRAMMAR_FORMAT_VERSION};
use crate::metadata::{lsp_modifier, lsp_token_type, metadata_for, LexerKind};
use crate::surface::Surface;

/// The Monarch tokenizer directory (relative to the package root).
pub const MONARCH_DIR: &str = "monarch";

/// The Monarch tokenizer file suffix, appended to the surface id.
pub const MONARCH_SUFFIX: &str = ".monarch.json";

/// The package-relative Monarch tokenizer path for a surface.
#[must_use]
pub fn monarch_path(surface: Surface) -> String {
    format!("{MONARCH_DIR}/{}{MONARCH_SUFFIX}", surface.id())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Monarch {
    format_version: u32,
    comment: String,
    default_token: &'static str,
    token_postfix: String,
    keywords: Vec<String>,
    literals: Vec<String>,
    builtin_types: Vec<String>,
    tokenizer: BTreeMap<&'static str, Vec<Rule>>,
}

/// One tokenizer rule: `[regex, token]`, `[regex, token, next]`, or
/// `[regex, {"cases": …}]`. Serialized as a JSON array.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Rule {
    Token(String, String),
    Next(String, String, &'static str),
    Cases(String, Cases),
}

/// A `cases` action. Monarch tries the guards in order, so the map is
/// serialized in insertion order whatever `serde_json`'s map ordering is.
#[derive(Debug)]
struct Cases(Vec<(String, String)>);

impl Serialize for Cases {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        struct Guards<'a>(&'a [(String, String)]);
        impl Serialize for Guards<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut map = serializer.serialize_map(Some(self.0.len()))?;
                for (guard, token) in self.0 {
                    map.serialize_entry(guard, token)?;
                }
                map.end()
            }
        }
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry("cases", &Guards(&self.0))?;
        map.end()
    }
}

fn rule(pattern: impl Into<String>, token: impl Into<String>) -> Rule {
    Rule::Token(pattern.into(), token.into())
}

fn push(pattern: impl Into<String>, token: impl Into<String>, next: &'static str) -> Rule {
    Rule::Next(pattern.into(), token.into(), next)
}

/// The Monarch token name for a class, refined by an optional modifier.
#[must_use]
pub fn monarch_token(class: HighlightClass, modifier: Option<HighlightModifier>) -> String {
    let base = match class {
        HighlightClass::Punctuation => "delimiter",
        HighlightClass::Escape => return "string.escape".to_string(),
        HighlightClass::Error => "invalid",
        other => lsp_token_type(other).unwrap_or("identifier"),
    };
    match modifier {
        Some(modifier) => format!("{base}.{}", lsp_modifier(modifier)),
        None => base.to_string(),
    }
}

/// The Monarch tokenizer JSON for one surface.
#[must_use]
pub fn monarch_json(surface: Surface) -> String {
    let metadata = metadata_for(surface);
    let lexer = metadata.lexer;
    let token = |class| monarch_token(class, None);
    let documentation = monarch_token(
        HighlightClass::Comment,
        Some(HighlightModifier::Documentation),
    );
    let comment = token(HighlightClass::Comment);
    let string = token(HighlightClass::String);
    let escape = token(HighlightClass::Escape);

    let (keywords, keyword_phrases) = split_words(metadata.keywords);
    let (literals, literal_phrases) = split_words(metadata.literals);
    let (builtin_types, type_phrases) = split_words(metadata.builtin_types);

    let mut root = vec![rule("[ \\t\\r\\n]+", "")];
    root.push(rule("///.*$", documentation.clone()));
    if lexer == LexerKind::MoxFamily {
        root.push(push(
            "/\\*\\*(?!/)",
            documentation.clone(),
            "@documentation",
        ));
    }
    root.push(rule("//.*$", comment.clone()));
    if lexer != LexerKind::Ifml {
        root.push(push("/\\*", comment.clone(), "@comment"));
    }
    root.push(push("\"", string.clone(), "@string"));
    if lexer == LexerKind::Rune {
        root.push(push("'", string.clone(), "@singleQuoted"));
    }
    let number = match lexer {
        LexerKind::Ifml => "[0-9]+(?:\\.[0-9]+)?",
        LexerKind::Rune => "[0-9]*\\.?[0-9]+(?:[eE][+-]?[0-9]+)?",
        LexerKind::MoxFamily => "-?[0-9]+",
    };
    root.push(rule(number, token(HighlightClass::Number)));
    root.push(rule(
        "@[A-Za-z_][A-Za-z0-9_]*",
        token(HighlightClass::Annotation),
    ));
    if lexer != LexerKind::Ifml {
        root.push(rule("\\^[A-Z][A-Za-z0-9_]*", token(HighlightClass::Type)));
        root.push(rule(
            "\\^[a-z_][A-Za-z0-9_]*",
            token(HighlightClass::Variable),
        ));
    }
    // Words that are not identifier-shaped (Rune's hyphenated keywords) need
    // their own rule ahead of the identifier rule, which would split them.
    for (phrases, class, modifier) in [
        (literal_phrases, HighlightClass::Constant, None),
        (keyword_phrases, HighlightClass::Keyword, None),
        (
            type_phrases,
            HighlightClass::Type,
            Some(HighlightModifier::DefaultLibrary),
        ),
    ] {
        if let Some(pattern) = alternation(&phrases) {
            root.push(rule(
                format!("{pattern}(?![A-Za-z0-9_-])"),
                monarch_token(class, modifier),
            ));
        }
    }
    let identifier = if lexer == LexerKind::Ifml {
        "[A-Za-z][A-Za-z0-9_]*"
    } else {
        "[A-Za-z_][A-Za-z0-9_]*"
    };
    let mut cases = Vec::new();
    if !literals.is_empty() {
        cases.push(("@literals".to_string(), token(HighlightClass::Constant)));
    }
    if !keywords.is_empty() {
        cases.push(("@keywords".to_string(), token(HighlightClass::Keyword)));
    }
    if !builtin_types.is_empty() {
        cases.push((
            "@builtinTypes".to_string(),
            monarch_token(
                HighlightClass::Type,
                Some(HighlightModifier::DefaultLibrary),
            ),
        ));
    }
    cases.push((
        "[A-Z][A-Za-z0-9_]*".to_string(),
        token(HighlightClass::Type),
    ));
    cases.push(("@default".to_string(), token(HighlightClass::Variable)));
    root.push(Rule::Cases(identifier.to_string(), Cases(cases)));
    root.push(rule(
        "->|=>|==|!=|<=|>=|~=|!~|&&|\\|\\||[=+\\-*/%<>!&|^~?]",
        token(HighlightClass::Operator),
    ));
    root.push(rule("[{}()\\[\\],.;:]", token(HighlightClass::Punctuation)));

    let general_escape = if lexer == LexerKind::Ifml {
        "\\\\[\"\\\\/bfnrt]"
    } else {
        "\\\\[\\s\\S]"
    };
    let mut tokenizer = BTreeMap::new();
    tokenizer.insert("root", root);
    tokenizer.insert(
        "string",
        vec![
            rule("\\\\u[0-9A-Fa-f]{4}", escape.clone()),
            rule(general_escape, escape.clone()),
            rule("[^\\\\\"]+", string.clone()),
            rule("\\\\", string.clone()),
            push("\"", string.clone(), "@pop"),
        ],
    );
    if lexer == LexerKind::Rune {
        tokenizer.insert(
            "singleQuoted",
            vec![
                rule("\\\\[\\s\\S]", escape),
                rule("[^\\\\']+", string.clone()),
                push("'", string, "@pop"),
            ],
        );
    }
    if lexer != LexerKind::Ifml {
        tokenizer.insert("comment", block_comment(&comment));
    }
    if lexer == LexerKind::MoxFamily {
        tokenizer.insert("documentation", block_comment(&documentation));
    }

    let monarch = Monarch {
        format_version: GRAMMAR_FORMAT_VERSION,
        comment: GENERATED_HEADER.to_string(),
        default_token: "",
        token_postfix: format!(".{}", surface.id()),
        keywords,
        literals,
        builtin_types,
        tokenizer,
    };
    let mut json =
        serde_json::to_string_pretty(&monarch).expect("the generated tokenizer serializes");
    json.push('\n');
    json
}

/// A non-nesting block comment state, matching the lexers.
fn block_comment(token: &str) -> Vec<Rule> {
    vec![
        rule("[^*]+", token),
        push("\\*/", token, "@pop"),
        rule("\\*", token),
    ]
}

/// Splits a vocabulary into sorted identifier-shaped words (matched through
/// the identifier rule's `cases`) and the rest (matched by their own rule).
fn split_words(words: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut identifiers = Vec::new();
    let mut phrases = Vec::new();
    for word in words {
        if word
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
        {
            identifiers.push((*word).to_string());
        } else {
            phrases.push((*word).to_string());
        }
    }
    identifiers.sort();
    phrases.sort();
    (identifiers, phrases)
}

/// A longest-first `(?:…)` alternation of escaped words, or `None`.
fn alternation(words: &[String]) -> Option<String> {
    if words.is_empty() {
        return None;
    }
    let mut sorted: Vec<&String> = words.iter().collect();
    sorted.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    let escaped: Vec<String> = sorted
        .iter()
        .map(|word| {
            word.chars()
                .flat_map(|character| {
                    let escape = !(character.is_ascii_alphanumeric() || character == '_');
                    escape.then_some('\\').into_iter().chain([character])
                })
                .collect()
        })
        .collect();
    Some(format!("(?:{})", escaped.join("|")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_names_follow_the_lsp_legend() {
        assert_eq!(monarch_token(HighlightClass::Keyword, None), "keyword");
        assert_eq!(monarch_token(HighlightClass::Constant, None), "enumMember");
        assert_eq!(
            monarch_token(HighlightClass::Punctuation, None),
            "delimiter"
        );
        assert_eq!(monarch_token(HighlightClass::Escape, None), "string.escape");
        assert_eq!(
            monarch_token(
                HighlightClass::Type,
                Some(HighlightModifier::DefaultLibrary)
            ),
            "type.defaultLibrary"
        );
    }

    #[test]
    fn every_surface_tokenizer_carries_its_keywords() {
        for surface in Surface::ALL {
            let value: serde_json::Value =
                serde_json::from_str(&monarch_json(surface)).expect("valid JSON");
            let metadata = metadata_for(surface);
            let keywords = value["keywords"].as_array().expect("a keyword array");
            let rendered = monarch_json(surface);
            for word in metadata.keywords {
                assert!(
                    keywords.iter().any(|keyword| keyword == word)
                        || rendered.contains(&word.replace('-', "\\\\-")),
                    "{} tokenizer is missing keyword `{word}`",
                    surface.id()
                );
            }
        }
    }

    #[test]
    fn hyphenated_words_get_their_own_rule() {
        let (identifiers, phrases) = split_words(&["to-int", "when", "one-of"]);
        assert_eq!(identifiers, ["when"]);
        assert_eq!(phrases, ["one-of", "to-int"]);
        assert_eq!(
            alternation(&phrases).as_deref(),
            Some("(?:one\\-of|to\\-int)")
        );
    }
}
