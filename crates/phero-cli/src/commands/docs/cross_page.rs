//! Checks that read more than one page: language coverage (`CM7`) and
//! template drift.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::frontmatter::split_frontmatter;
use super::structure::{scan_structure, tutorial_step_number, Structure};
use super::{Finding, PageFacts};

/// `templates/<type>.md` → its exemplar in the Guide tree.
const TEMPLATE_EXEMPLARS: [(&str, &str); 5] = [
    ("overview", "docs/guide/mox/overview.md"),
    (
        "tutorial",
        "docs/guide/mox/tutorials/your-first-domain-model.md",
    ),
    ("how-to", "docs/guide/mox/how-to/add-an-enum.md"),
    ("concept", "docs/guide/mox/concepts/modelling-not-coding.md"),
    ("reference", "docs/guide/mox/reference/classes.md"),
];

pub(super) fn check_language_coverage(pages: &[PageFacts], findings: &mut Vec<Finding>) {
    let mut languages: BTreeMap<String, (bool, PathBuf)> = BTreeMap::new();
    for page in pages {
        let entry = languages
            .entry(page.language.clone())
            .or_insert_with(|| (false, page.path.clone()));
        if page.page_type == "overview" {
            entry.0 = true;
        }
    }
    for (language, (has_overview, path)) in languages {
        if !has_overview {
            findings.push(Finding {
                path,
                line: 1,
                rule: "CM7",
                message: format!(
                    "language `{language}` has pages but no `overview` page; the overview is the entry point the navigation depends on"
                ),
            });
        }
    }
}

pub(super) fn check_template_drift(root: &Path, findings: &mut Vec<Finding>) -> anyhow::Result<()> {
    let templates = root.join("docs/documentation/templates");
    if !templates.is_dir() {
        findings.push(Finding {
            path: templates,
            line: 1,
            rule: "CM16",
            message: "missing the template directory — run from the repository root".to_string(),
        });
        return Ok(());
    }

    for (page_type, exemplar) in TEMPLATE_EXEMPLARS {
        let template_path = templates.join(format!("{page_type}.md"));
        let exemplar_path = root.join(exemplar);

        let template = match structure_of(&template_path) {
            Ok(structure) => structure,
            Err(message) => {
                findings.push(Finding {
                    path: template_path,
                    line: 1,
                    rule: "CM16",
                    message,
                });
                continue;
            }
        };
        let exemplar_structure = match structure_of(&exemplar_path) {
            Ok(structure) => structure,
            Err(message) => {
                findings.push(Finding {
                    path: exemplar_path,
                    line: 1,
                    rule: "CM16",
                    message,
                });
                continue;
            }
        };

        let template_headings = normalize_for_drift(&template.headings);
        let exemplar_headings = normalize_for_drift(&exemplar_structure.headings);
        if template_headings != exemplar_headings {
            findings.push(Finding {
                path: template_path,
                line: 1,
                rule: "CM16",
                message: format!(
                    "template structure drifted from its exemplar `{exemplar}`: expected {:?}, found {:?}",
                    exemplar_headings, template_headings
                ),
            });
        }
    }
    Ok(())
}

fn structure_of(path: &Path) -> Result<Structure, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let (_, body, start) = split_frontmatter(&source)
        .map_err(|error| format!("{}:{}: {}", path.display(), error.line, error.message))?;
    Ok(scan_structure(body, start))
}

/// Collapses `## Step <n> — …` runs to one `Step` entry so a template's single
/// placeholder matches any number of tutorial steps.
fn normalize_for_drift(headings: &[(String, usize)]) -> Vec<String> {
    let mut normalized = Vec::new();
    let mut in_steps = false;
    for (heading, _) in headings {
        if tutorial_step_number(heading).is_some() {
            if !in_steps {
                normalized.push("Step".to_string());
                in_steps = true;
            }
        } else {
            in_steps = false;
            normalized.push(heading.clone());
        }
    }
    normalized
}
