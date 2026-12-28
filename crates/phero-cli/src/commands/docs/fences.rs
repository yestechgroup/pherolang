//! Example fences: classification, the fragment rules, and the verdict on
//! each compiled example (`CM10`–`CM11a`, `E11`–`E12`). `examples` compiles.

use std::path::Path;

use super::examples::compile_fence;
use super::structure::{Fence, Structure};
use super::{bump_compiled, Finding};

#[derive(Default)]
struct FenceOptions {
    fragment: bool,
    invalid: Option<String>,
    fixture: Option<String>,
}

fn parse_fence_options(suffix: &str) -> Result<FenceOptions, String> {
    let mut options = FenceOptions::default();
    let suffix = suffix.trim();
    if suffix.is_empty() {
        return Ok(options);
    }
    for part in suffix.split(',') {
        let part = part.trim();
        if part == "fragment" {
            options.fragment = true;
        } else if let Some(code) = part.strip_prefix("invalid=") {
            let code = code.trim();
            if code.is_empty() {
                return Err("`invalid=` needs the expected diagnostic code".to_string());
            }
            options.invalid = Some(code.to_string());
        } else if let Some(fixture) = part.strip_prefix("fixture=") {
            let fixture = fixture.trim();
            if fixture.is_empty() {
                return Err("`fixture=` needs a repository-root path".to_string());
            }
            options.fixture = Some(fixture.to_string());
        } else {
            return Err(format!(
                "unknown fence attribute `{part}` — use `fragment`, `invalid=<CODE>`, or `fixture=<PATH>`"
            ));
        }
    }
    Ok(options)
}

pub(super) fn check_fences(
    root: &Path,
    path: &Path,
    structure: &Structure,
    findings: &mut Vec<Finding>,
) {
    for (line, info) in &structure.indented {
        findings.push(Finding::new(
            path,
            *line,
            "CM10",
            format!(
                "Phero fence `{info}` is indented; the site pipeline requires an unindented fence"
            ),
        ));
    }

    let mut complete = 0usize;
    let mut illustrative = 0usize;

    for fence in &structure.fences {
        let Some((surface, suffix)) = split_fence_info(&fence.info) else {
            continue;
        };
        // Non-Phero languages belong to the site's fence-language gate, not
        // this one.
        if !is_phero_surface(&surface) {
            continue;
        }
        let surface = surface.to_ascii_lowercase();

        let options = match parse_fence_options(&suffix) {
            Ok(options) => options,
            Err(message) => {
                findings.push(Finding::new(path, fence.line, "CM10", message));
                continue;
            }
        };

        if options.fragment {
            illustrative += 1;
            if options.invalid.is_some() || options.fixture.is_some() {
                findings.push(Finding::new(
                    path,
                    fence.line,
                    "CM10",
                    "a fragment does not compile; drop `invalid`/`fixture`",
                ));
            }
            if !fence_allows_fragment(fence) {
                findings.push(Finding::new(
                    path,
                    fence.line,
                    "CM11a",
                    format!(
                        "`{surface},fragment` is allowed only under `## Syntax` (reference pages) \
                         or `## Solution` (how-to pages)"
                    ),
                ));
            }
            continue;
        }

        let outcome = match compile_fence(
            root,
            path,
            &surface,
            &fence.body,
            options.fixture.as_deref(),
        ) {
            Ok(outcome) => outcome,
            Err(message) => {
                findings.push(Finding::new(path, fence.line, "CM10", message));
                continue;
            }
        };

        match &options.invalid {
            Some(code) => {
                if outcome.ok() {
                    findings.push(Finding::new(
                        path,
                        fence.line,
                        "CM10",
                        format!("invalid example compiled; expected it to fail with `{code}`"),
                    ));
                } else if !mentions_code(&outcome.rendered, code) {
                    findings.push(Finding::new(
                        path,
                        fence.line,
                        "CM10",
                        format!(
                            "invalid example failed without `{code}`; first error: {}",
                            outcome.first_error()
                        ),
                    ));
                }
            }
            None => {
                if outcome.ok() {
                    complete += 1;
                    bump_compiled();
                } else {
                    findings.push(Finding::new(
                        path,
                        fence.line,
                        "CM10",
                        format!("example does not compile: {}", outcome.first_error()),
                    ));
                }
            }
        }
    }

    if illustrative > 0 && complete == 0 {
        findings.push(Finding::new(
            path,
            structure.fences.first().map_or(1, |fence| fence.line),
            "CM11a",
            "a page with syntax illustrations must also carry at least one complete example",
        ));
    }
}

fn fence_allows_fragment(fence: &Fence) -> bool {
    matches!(fence.section.as_deref(), Some("Syntax") | Some("Solution"))
}

fn is_phero_surface(surface: &str) -> bool {
    matches!(
        surface.to_ascii_lowercase().as_str(),
        "mox"
            | "ddd"
            | "ifml"
            | "dmn"
            | "cmmn"
            | "evt"
            | "deploy"
            | "uc"
            | "intent"
            | "actor"
            | "rosetta"
    )
}

fn split_fence_info(info: &str) -> Option<(String, String)> {
    let info = info.trim();
    if info.is_empty() {
        return None;
    }
    let Some((surface, suffix)) = info.split_once(',') else {
        return Some((info.to_string(), String::new()));
    };
    Some((surface.trim().to_string(), suffix.trim().to_string()))
}

fn mentions_code(rendered: &str, code: &str) -> bool {
    rendered.match_indices(code).any(|(index, _)| {
        let before = rendered[..index].chars().next_back();
        let after = rendered[index + code.len()..].chars().next();
        !before.is_some_and(|ch| ch.is_ascii_alphanumeric())
            && !after.is_some_and(|ch| ch.is_ascii_alphanumeric())
    })
}
