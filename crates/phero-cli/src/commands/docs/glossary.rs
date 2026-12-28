//! The glossary source (`docs/documentation/glossary.yaml`) and its parser.

use std::collections::BTreeSet;

use super::frontmatter::{split_inline_list, unquote};

#[derive(Debug, Default)]
pub(super) struct Glossary {
    pub(super) terms: Vec<GlossaryTerm>,
    pub(super) canonical_terms: Vec<String>,
    pub(super) acronyms: Vec<Acronym>,
    pub(super) implementation_words: BTreeSet<String>,
    pub(super) implementation_identifiers: BTreeSet<String>,
    pub(super) implementation_patterns: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct GlossaryTerm {
    pub(super) term: String,
    pub(super) aliases: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Acronym {
    pub(super) acronym: String,
    pub(super) scope: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlossarySection {
    None,
    Terms,
    Acronyms,
    Implementation,
}

pub(super) fn parse_glossary(text: &str) -> Result<Glossary, String> {
    let mut glossary = Glossary::default();
    let mut section = GlossarySection::None;
    let mut current_term: Option<GlossaryTerm> = None;
    let mut current_acronym: Option<Acronym> = None;
    let mut implementation_key: Option<&str> = None;

    let finish_term = |glossary: &mut Glossary, current: &mut Option<GlossaryTerm>| {
        if let Some(term) = current.take() {
            glossary.canonical_terms.push(term.term.clone());
            glossary.terms.push(term);
        }
    };
    let finish_acronym = |glossary: &mut Glossary, current: &mut Option<Acronym>| {
        if let Some(acronym) = current.take() {
            glossary.acronyms.push(acronym);
        }
    };

    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();

        if indent == 0 {
            finish_term(&mut glossary, &mut current_term);
            finish_acronym(&mut glossary, &mut current_acronym);
            implementation_key = None;
            section = match trimmed {
                "terms:" => GlossarySection::Terms,
                "acronyms:" => GlossarySection::Acronyms,
                "implementation_vocabulary:" => GlossarySection::Implementation,
                "formatVersion:" => GlossarySection::None,
                other if other.starts_with("formatVersion:") => GlossarySection::None,
                other => {
                    return Err(format!(
                        "line {}: unknown glossary section `{other}`",
                        index + 1
                    ))
                }
            };
            continue;
        }

        match section {
            GlossarySection::Terms => {
                if let Some(rest) = trimmed.strip_prefix("- ") {
                    finish_term(&mut glossary, &mut current_term);
                    let (key, value) = split_key_value(rest, index)?;
                    let mut term = GlossaryTerm::default();
                    if key == "term" {
                        term.term = value;
                    } else {
                        return Err(format!(
                            "line {}: a term entry must start with `term:`",
                            index + 1
                        ));
                    }
                    current_term = Some(term);
                } else {
                    let (key, value) = split_key_value(trimmed, index)?;
                    let term = current_term.as_mut().ok_or_else(|| {
                        format!("line {}: term field outside an entry", index + 1)
                    })?;
                    match key.as_str() {
                        "definition" => {}
                        "aliases" => term.aliases = parse_inline_list(&value),
                        other => {
                            return Err(format!("line {}: unknown term field `{other}`", index + 1))
                        }
                    }
                }
            }
            GlossarySection::Acronyms => {
                if let Some(rest) = trimmed.strip_prefix("- ") {
                    finish_acronym(&mut glossary, &mut current_acronym);
                    let (key, value) = split_key_value(rest, index)?;
                    if key != "acronym" {
                        return Err(format!(
                            "line {}: an acronym entry must start with `acronym:`",
                            index + 1
                        ));
                    }
                    current_acronym = Some(Acronym {
                        acronym: value,
                        scope: "all".to_string(),
                    });
                } else {
                    let (key, value) = split_key_value(trimmed, index)?;
                    let acronym = current_acronym.as_mut().ok_or_else(|| {
                        format!("line {}: acronym field outside an entry", index + 1)
                    })?;
                    match key.as_str() {
                        "expansion" => {}
                        "scope" => acronym.scope = value,
                        other => {
                            return Err(format!(
                                "line {}: unknown acronym field `{other}`",
                                index + 1
                            ))
                        }
                    }
                }
            }
            GlossarySection::Implementation => {
                if let Some(rest) = trimmed.strip_prefix("- ") {
                    let key = implementation_key.ok_or_else(|| {
                        format!(
                            "line {}: implementation vocabulary item outside a list",
                            index + 1
                        )
                    })?;
                    let value = unquote(rest);
                    match key {
                        "words" => {
                            glossary
                                .implementation_words
                                .insert(value.to_ascii_lowercase());
                        }
                        "identifiers" => {
                            glossary.implementation_identifiers.insert(value);
                        }
                        "patterns" => glossary.implementation_patterns.push(value),
                        other => {
                            return Err(format!(
                                "line {}: unknown implementation list `{other}`",
                                index + 1
                            ))
                        }
                    }
                } else {
                    let (key, value) = split_key_value(trimmed, index)?;
                    if !value.is_empty() {
                        return Err(format!(
                            "line {}: implementation list `{key}` must be a block list",
                            index + 1
                        ));
                    }
                    implementation_key = Some(match key.as_str() {
                        "words" => "words",
                        "identifiers" => "identifiers",
                        "patterns" => "patterns",
                        other => {
                            return Err(format!(
                                "line {}: unknown implementation list `{other}`",
                                index + 1
                            ))
                        }
                    });
                }
            }
            GlossarySection::None => {}
        }
    }
    finish_term(&mut glossary, &mut current_term);
    finish_acronym(&mut glossary, &mut current_acronym);

    if glossary.canonical_terms.is_empty() {
        return Err("glossary declares no terms".to_string());
    }
    Ok(glossary)
}

fn split_key_value(line: &str, index: usize) -> Result<(String, String), String> {
    let Some((key, value)) = line.split_once(':') else {
        return Err(format!("line {}: expected `key: value`", index + 1));
    };
    let key = key.trim().to_string();
    let value = value.trim().to_string();
    if key.is_empty() {
        return Err(format!("line {}: empty key", index + 1));
    }
    Ok((key, value))
}

fn parse_inline_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
        return Vec::new();
    }
    split_inline_list(&trimmed[1..trimmed.len() - 1])
}
