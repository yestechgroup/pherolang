//! Frontmatter: the `---` block's parser and the content model's closed
//! vocabularies, required fields, and path agreement (`CM1`–`CM8`,
//! `IA1`–`IA3`).

use std::collections::BTreeMap;
use std::path::Path;

use super::{Finding, PageFacts};

const REQUIRED_FIELDS: [&str; 10] = [
    "title",
    "description",
    "type",
    "language",
    "section",
    "order",
    "status",
    "docStatus",
    "audience",
    "lastReviewed",
];

const ALLOWED_FIELDS: [&str; 12] = [
    "title",
    "description",
    "type",
    "language",
    "section",
    "order",
    "status",
    "docStatus",
    "audience",
    "prerequisites",
    "related",
    "lastReviewed",
];

const PAGE_TYPES: [&str; 6] = [
    "overview",
    "tutorial",
    "how-to",
    "concept",
    "reference",
    "integration",
];

pub(super) const LANGUAGES: [&str; 10] = [
    "mox", "ddd", "ifml", "dmn", "cmmn", "evt", "deploy", "uc", "intent", "platform",
];

const STATUSES: [&str; 4] = ["experimental", "draft", "stable", "deprecated"];
const DOC_STATUSES: [&str; 3] = ["stub", "draft", "complete"];

pub(super) type Frontmatter = BTreeMap<String, FieldValue>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FieldValue {
    Scalar(String),
    List(Vec<String>),
}

impl FieldValue {
    pub(super) fn scalar(&self) -> Option<&str> {
        match self {
            FieldValue::Scalar(value) => Some(value),
            FieldValue::List(_) => None,
        }
    }

    pub(super) fn list(&self) -> Option<&[String]> {
        match self {
            FieldValue::List(values) => Some(values),
            FieldValue::Scalar(_) => None,
        }
    }
}

#[derive(Debug)]
pub(super) struct FrontmatterError {
    pub(super) line: usize,
    pub(super) message: String,
}

/// Splits `---` frontmatter from the body. Returns the fields, the body, and
/// the 1-based line number of the body's first line.
pub(super) fn split_frontmatter(
    source: &str,
) -> Result<(Frontmatter, &str, usize), FrontmatterError> {
    let lines: Vec<&str> = source.split('\n').collect();
    if lines.first().is_none_or(|line| line.trim_end() != "---") {
        return Err(FrontmatterError {
            line: 1,
            message: "missing frontmatter: every Guide page starts with a `---` block \
                      (docs/documentation/CONTENT_MODEL.md §1)"
                .to_string(),
        });
    }
    let end = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| line.trim_end() == "---")
        .map(|(index, _)| index)
        .ok_or_else(|| FrontmatterError {
            line: 1,
            message: "unterminated frontmatter: no closing `---` line".to_string(),
        })?;

    let mut fields = Frontmatter::new();
    for (index, line) in lines.iter().enumerate().take(end).skip(1) {
        let number = index + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') || trimmed.starts_with('-') {
            return Err(FrontmatterError {
                line: number,
                message: "unsupported frontmatter form: only top-level `key: value` and \
                          inline `[a, b]` lists are allowed (CONTENT_MODEL.md §1)"
                    .to_string(),
            });
        }
        let Some((key, raw)) = trimmed.split_once(':') else {
            return Err(FrontmatterError {
                line: number,
                message: format!("frontmatter line `{trimmed}` is not `key: value`"),
            });
        };
        let key = key.trim().to_string();
        if fields.contains_key(&key) {
            return Err(FrontmatterError {
                line: number,
                message: format!("duplicate frontmatter field `{key}`"),
            });
        }
        fields.insert(key, parse_field_value(raw.trim()));
    }

    // The body is the source from the byte after the closing `---` line.
    let mut offset = 0usize;
    let mut body_offset = source.len();
    for (index, line) in lines.iter().enumerate() {
        let next = (offset + line.len() + 1).min(source.len());
        if index == end {
            body_offset = next;
            break;
        }
        offset = next;
    }
    let body = &source[body_offset..];
    Ok((fields, body, end + 2))
}

fn parse_field_value(raw: &str) -> FieldValue {
    if raw.starts_with('[') && raw.ends_with(']') {
        FieldValue::List(split_inline_list(&raw[1..raw.len() - 1]))
    } else {
        FieldValue::Scalar(unquote(raw))
    }
}

pub(super) fn unquote(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        let first = bytes[0];
        let last = bytes[trimmed.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

pub(super) fn split_inline_list(inner: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in inner.chars() {
        match quote {
            Some(open) => {
                if ch == open {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                ',' => {
                    let item = current.trim();
                    if !item.is_empty() {
                        items.push(item.to_string());
                    }
                    current.clear();
                }
                _ => current.push(ch),
            },
        }
    }
    let item = current.trim();
    if !item.is_empty() {
        items.push(item.to_string());
    }
    items
}

pub(super) fn check_frontmatter(
    root: &Path,
    path: &Path,
    frontmatter: &Frontmatter,
    body: &str,
    findings: &mut Vec<Finding>,
) -> Option<PageFacts> {
    let mut ok = true;

    let mut push = |rule: &'static str, message: String| {
        findings.push(Finding::new(path, 1, rule, message));
    };

    for key in frontmatter.keys() {
        if !ALLOWED_FIELDS.contains(&key.as_str()) {
            push(
                "CM2",
                format!("unknown frontmatter field `{key}` — extend CONTENT_MODEL.md first"),
            );
            ok = false;
        }
    }
    for field in REQUIRED_FIELDS {
        if !frontmatter.contains_key(field) {
            push(
                "CM2",
                format!("missing required frontmatter field `{field}`"),
            );
            ok = false;
        }
    }

    let scalar = |field: &str| {
        frontmatter
            .get(field)
            .and_then(FieldValue::scalar)
            .map(str::to_string)
    };
    let list = |field: &str| {
        frontmatter
            .get(field)
            .and_then(FieldValue::list)
            .map(<[String]>::to_vec)
    };

    let page_type = scalar("type");
    if let Some(value) = &page_type {
        if !PAGE_TYPES.contains(&value.as_str()) {
            push(
                "CM1",
                format!("`type: {value}` is not one of {}", PAGE_TYPES.join(", ")),
            );
            ok = false;
        }
    }
    let language = scalar("language");
    if let Some(value) = &language {
        if !LANGUAGES.contains(&value.as_str()) {
            push(
                "CM1",
                format!("`language: {value}` is not one of {}", LANGUAGES.join(", ")),
            );
            ok = false;
        }
    }
    if let Some(value) = scalar("status") {
        if !STATUSES.contains(&value.as_str()) {
            push(
                "CM1",
                format!("`status: {value}` is not one of {}", STATUSES.join(", ")),
            );
            ok = false;
        }
    }
    if let Some(value) = scalar("docStatus") {
        if !DOC_STATUSES.contains(&value.as_str()) {
            push(
                "CM1",
                format!(
                    "`docStatus: {value}` is not one of {}",
                    DOC_STATUSES.join(", ")
                ),
            );
            ok = false;
        }
    }
    if let Some(value) = scalar("section") {
        if !is_kebab_case(&value) {
            push(
                "CM1",
                format!("`section: {value}` must be kebab-case (for example `language-semantics`)"),
            );
            ok = false;
        }
    }
    if let Some(value) = scalar("order") {
        if value.parse::<i64>().is_err() {
            push("CM2", format!("`order: {value}` must be an integer"));
            ok = false;
        }
    }
    if let Some(value) = scalar("lastReviewed") {
        if !is_iso_date(&value) {
            push(
                "CM2",
                format!("`lastReviewed: {value}` must be an ISO date (YYYY-MM-DD)"),
            );
            ok = false;
        }
    }
    if let Some(value) = scalar("description") {
        let len = value.chars().count();
        if len > 160 {
            push(
                "CM1",
                format!("`description` is {len} characters; the limit is 160"),
            );
        }
    }
    match list("audience") {
        Some(audience) if !audience.is_empty() => {}
        Some(_) => {
            push(
                "CM2",
                "`audience` must name at least one audience".to_string(),
            );
            ok = false;
        }
        None => {}
    }

    // CM3: the frontmatter title and the body H1 must agree.
    let body_title = first_h1(body);
    match (scalar("title"), body_title) {
        (Some(title), Some(h1)) if title == h1 => {}
        (Some(title), Some(h1)) => push(
            "CM3",
            format!("frontmatter title \"{title}\" does not match the `#` heading \"{h1}\""),
        ),
        (Some(_), None) => push("CM3", "the page has no `#` heading".to_string()),
        (None, _) => {}
    }

    // CM6: prerequisites and related resolve to real page sources.
    for field in ["prerequisites", "related"] {
        for target in list(field).unwrap_or_default() {
            if !root.join(&target).is_file() {
                push(
                    "CM6",
                    format!("`{field}` entry `{target}` does not name an existing page"),
                );
                ok = false;
            }
        }
    }

    // IA3: the page's directory must agree with its type, and its language
    // directory with its `language` field.
    let (directory_language, directory_type) = page_location(path);
    if let (Some(type_value), Some(directory_type)) = (&page_type, directory_type) {
        if type_value != &directory_type {
            push(
                "IA3",
                format!(
                    "`type: {type_value}` does not match the directory, which holds `{directory_type}` pages"
                ),
            );
            ok = false;
        }
    }
    if let (Some(language), Some(directory_language)) = (&language, directory_language) {
        if language != &directory_language {
            push(
                "IA3",
                format!(
                    "`language: {language}` does not match the language directory `{directory_language}`"
                ),
            );
            ok = false;
        }
    }

    if !ok {
        return None;
    }
    Some(PageFacts {
        path: path.to_path_buf(),
        page_type: page_type?,
        language: language?,
    })
}

fn is_kebab_case(value: &str) -> bool {
    !value.is_empty()
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn is_iso_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
    {
        return false;
    }
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn first_h1(body: &str) -> Option<String> {
    let mut in_fence = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// The language directory and the type directory a page sits in, relative to
/// the Guide root.
fn page_location(path: &Path) -> (Option<String>, Option<String>) {
    let components: Vec<String> = path
        .components()
        .filter_map(|component| component.as_os_str().to_str().map(str::to_string))
        .collect();
    let Some(guide) = components.iter().position(|part| part == "guide") else {
        return (None, None);
    };
    let language = components.get(guide + 1).cloned();
    let file = components.last().cloned().unwrap_or_default();
    let directory_type = if file == "overview.md" {
        Some("overview".to_string())
    } else {
        components
            .get(guide + 2)
            .map(|directory| match directory.as_str() {
                "tutorials" => "tutorial",
                "how-to" => "how-to",
                "concepts" => "concept",
                "reference" => "reference",
                other => other,
            })
            .map(str::to_string)
    };
    (language, directory_type)
}
