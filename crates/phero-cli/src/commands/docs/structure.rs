//! Page structure: the heading and fence scan every other check reads, and
//! each page type's heading set.

use std::path::Path;

use super::Finding;

const OVERVIEW_HEADINGS: [&str; 7] = [
    "What is it?",
    "What problems does it solve?",
    "Key capabilities",
    "A simple example",
    "How it fits into Phero Lang",
    "Getting started",
    "Further reading",
];

const HOW_TO_HEADINGS: [&str; 5] = [
    "Problem",
    "Prerequisites",
    "Solution",
    "Example",
    "Related reference",
];

const CONCEPT_HEADINGS: [&str; 6] = [
    "Overview",
    "Why does it matter?",
    "How it works",
    "Example",
    "Relationship to other concepts",
    "Further reading",
];

const REFERENCE_HEADINGS: [&str; 6] = [
    "Syntax",
    "Semantics",
    "Constraints",
    "Examples",
    "Diagnostics",
    "Compatibility",
];

const INTEGRATION_HEADINGS: [&str; 4] = [
    "Contract summary",
    "Wire format",
    "Versioning",
    "Consumer checklist",
];

const TUTORIAL_PREFIX: [&str; 3] = ["What you'll learn", "Prerequisites", "What we're building"];
const TUTORIAL_SUFFIX: [&str; 3] = ["Complete example", "Expected result", "Next steps"];

pub(super) struct Fence {
    pub(super) info: String,
    pub(super) body: String,
    /// 1-based line of the opening fence.
    pub(super) line: usize,
    /// The `##` heading the fence sits under, if any.
    pub(super) section: Option<String>,
}

pub(super) struct Structure {
    pub(super) headings: Vec<(String, usize)>,
    pub(super) fences: Vec<Fence>,
    /// Indented Phero fences: (line, info).
    pub(super) indented: Vec<(usize, String)>,
    /// Every fenced region as 0-based body line indices (start, end), so the
    /// prose scan never reads code as prose.
    pub(super) spans: Vec<(usize, usize)>,
}

pub(super) fn scan_structure(body: &str, body_start: usize) -> Structure {
    let lines: Vec<&str> = body.split('\n').collect();
    let mut headings = Vec::new();
    let mut fences = Vec::new();
    let mut indented = Vec::new();
    let mut spans = Vec::new();
    let mut current_section: Option<String> = None;
    let mut index = 0;

    while index < lines.len() {
        let line = lines[index];
        let line_number = body_start + index;

        // An indented Phero fence is a site-pipeline violation even though
        // Markdown may accept it; record it and skip to its closing fence so
        // its body is not scanned as prose.
        if line.starts_with(char::is_whitespace) {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("```") {
                if rest.trim_start().starts_with("mox") {
                    indented.push((line_number, rest.trim().to_string()));
                }
                let start = index;
                index += 1;
                while index < lines.len() && lines[index].trim() != "```" {
                    index += 1;
                }
                spans.push((start, index.min(lines.len().saturating_sub(1))));
                index += 1;
                continue;
            }
        }

        if let Some(rest) = line.strip_prefix("```") {
            let info = rest.trim().to_string();
            let start = index;
            index += 1;
            let mut body_lines = Vec::new();
            while index < lines.len() && !lines[index].starts_with("```") {
                body_lines.push(lines[index]);
                index += 1;
            }
            spans.push((start, index.min(lines.len().saturating_sub(1))));
            fences.push(Fence {
                info,
                body: body_lines.join("\n"),
                line: line_number,
                section: current_section.clone(),
            });
            index += 1; // closing fence
            continue;
        }

        if let Some(rest) = line.strip_prefix("## ") {
            if !rest.starts_with('#') {
                let heading = rest.trim().to_string();
                current_section = Some(heading.clone());
                headings.push((heading, line_number));
            }
        }
        index += 1;
    }

    Structure {
        headings,
        fences,
        indented,
        spans,
    }
}

pub(super) fn check_headings(
    path: &Path,
    page_type: &str,
    headings: &[(String, usize)],
    findings: &mut Vec<Finding>,
) {
    let texts: Vec<&str> = headings.iter().map(|(text, _)| text.as_str()).collect();
    let first_line = headings.first().map_or(1, |(_, line)| *line);

    let mut push = |message: String| {
        findings.push(Finding::new(path, first_line, "CM4", message));
    };

    match page_type {
        "overview" => compare_sequence(&texts, &OVERVIEW_HEADINGS, &mut push),
        "how-to" => compare_sequence(&texts, &HOW_TO_HEADINGS, &mut push),
        "concept" => compare_sequence(&texts, &CONCEPT_HEADINGS, &mut push),
        "reference" => compare_sequence(&texts, &REFERENCE_HEADINGS, &mut push),
        "integration" => compare_sequence(&texts, &INTEGRATION_HEADINGS, &mut push),
        "tutorial" => check_tutorial(&texts, &mut push),
        _ => {}
    }
}

fn compare_sequence(texts: &[&str], expected: &[&str], push: &mut impl FnMut(String)) {
    if texts == expected {
        return;
    }
    for (index, heading) in expected.iter().enumerate() {
        match texts.get(index) {
            Some(actual) if actual == heading => {}
            Some(actual) => {
                push(format!(
                    "expected `## {heading}` at position {}, found `## {actual}`",
                    index + 1
                ));
                return;
            }
            None => {
                push(format!("missing required heading `## {heading}`"));
                return;
            }
        }
    }
    if let Some(extra) = texts.get(expected.len()) {
        push(format!("unexpected extra heading `## {extra}`"));
    }
}

fn check_tutorial(texts: &[&str], push: &mut impl FnMut(String)) {
    let mut index = 0;
    for heading in TUTORIAL_PREFIX {
        match texts.get(index) {
            Some(actual) if *actual == heading => index += 1,
            Some(actual) => {
                push(format!("expected `## {heading}`, found `## {actual}`"));
                return;
            }
            None => {
                push(format!("missing required heading `## {heading}`"));
                return;
            }
        }
    }

    let mut steps = 0;
    while let Some(heading) = texts.get(index) {
        let Some(number) = tutorial_step_number(heading) else {
            break;
        };
        steps += 1;
        if number != steps {
            push(format!(
                "tutorial steps must be numbered from 1 in order; found step {number} where {steps} was expected"
            ));
            return;
        }
        index += 1;
    }
    if steps == 0 {
        push("a tutorial needs at least one `## Step <n> — <title>` heading".to_string());
        return;
    }

    for heading in TUTORIAL_SUFFIX {
        match texts.get(index) {
            Some(actual) if *actual == heading => index += 1,
            Some(actual) => {
                push(format!("expected `## {heading}`, found `## {actual}`"));
                return;
            }
            None => {
                push(format!("missing required heading `## {heading}`"));
                return;
            }
        }
    }
    if let Some(extra) = texts.get(index) {
        push(format!("unexpected extra heading `## {extra}`"));
    }
}

pub(super) fn tutorial_step_number(heading: &str) -> Option<usize> {
    let rest = heading.strip_prefix("Step ")?;
    let (number, title) = rest.split_once(" — ")?;
    if title.trim().is_empty() {
        return None;
    }
    number.trim().parse().ok()
}
