//! `pherolang docs lint`: the documentation quality gate.
//!
//! The contract is `docs/documentation/CONTENT_MODEL.md` (structure and
//! frontmatter) and `docs/documentation/EDITORIAL_POLICY.md` (the normative
//! rules); this module is the `[CI]` half of that contract. It is deliberately
//! compiler-backed: every `mox` fence in the Guide tree is compiled through the
//! same entry point `pherolang check` uses, so a documentation example cannot
//! teach syntax the compiler rejects.
//!
//! The gates, in the order they are documented:
//!
//! | Gate | Rule ids | What it checks |
//! |---|---|---|
//! | content model | `CM1`–`CM8`, `IA1`–`IA3` | frontmatter present, closed vocabularies, required fields, heading sets, title agreement, prerequisite paths |
//! | examples | `CM10`–`CM11a`, `E11`–`E12` | fence classification, compilation, `mox,invalid=<CODE>` assertions, self-containment |
//! | vocabulary | `CM12`, `E5` | implementation vocabulary absent from reader-facing pages |
//! | history | `CM13`, `E16` | no issue numbers in Guide prose |
//! | terminology | `CM14`, `E6`–`E7` | canonical terms, banned aliases, defined acronyms |
//! | coverage | `CM7` | every documented language has an overview |
//! | templates | `CM16` | each template's heading sequence still matches its exemplar |
//!
//! Usage: `pherolang docs lint [paths...] [--glossary <file>]`, run from the
//! repository root. Paths default to `docs/guide`; the template drift check
//! always reads `docs/documentation/templates` and the exemplars under
//! `docs/guide/mox`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context};
use clap::Subcommand;

use cross_page::{check_language_coverage, check_template_drift};
use fences::check_fences;
use frontmatter::{check_frontmatter, split_frontmatter};
use glossary::{parse_glossary, Glossary};
use prose::{check_history, check_implementation_vocabulary, check_terminology, prose_lines};
use structure::{check_headings, scan_structure};

mod cross_page;
mod examples;
mod fences;
mod frontmatter;
mod glossary;
mod prose;
mod structure;
#[cfg(test)]
mod tests;

/// The `docs` namespace. One verb for now: `lint`.
#[derive(Debug, Subcommand)]
pub(crate) enum DocsCommand {
    /// Lint documentation pages against the content model and editorial
    /// policy; exits `1` on any finding.
    Lint {
        /// Pages or directories to lint (default: `docs/guide`, and the
        /// template drift check under `docs/documentation/templates`).
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Glossary source (default: `docs/documentation/glossary.yaml`).
        #[arg(long, value_name = "FILE")]
        glossary: Option<PathBuf>,
    },
}

/// Runs one `docs` subcommand.
pub(crate) fn run(action: DocsCommand) -> anyhow::Result<ExitCode> {
    match action {
        DocsCommand::Lint { paths, glossary } => lint(paths, glossary),
    }
}

/// One lint finding: where, which rule, and what to do about it.
#[derive(Debug)]
struct Finding {
    path: PathBuf,
    line: usize,
    rule: &'static str,
    message: String,
}

impl Finding {
    fn new(path: &Path, line: usize, rule: &'static str, message: impl Into<String>) -> Self {
        Finding {
            path: path.to_path_buf(),
            line,
            rule,
            message: message.into(),
        }
    }
}

/// The page facts the cross-page checks need.
struct PageFacts {
    path: PathBuf,
    page_type: String,
    language: String,
}

fn lint(paths: Vec<PathBuf>, glossary: Option<PathBuf>) -> anyhow::Result<ExitCode> {
    let root = std::env::current_dir().context("cannot read the current directory")?;

    let glossary_path = glossary.unwrap_or_else(|| root.join("docs/documentation/glossary.yaml"));
    let glossary_text = fs::read_to_string(&glossary_path).with_context(|| {
        format!(
            "cannot read the glossary at {} — run from the repository root",
            glossary_path.display()
        )
    })?;
    let glossary = parse_glossary(&glossary_text).map_err(|message| {
        anyhow::anyhow!("invalid glossary {}: {message}", glossary_path.display())
    })?;

    let (scanned, default_guide) = if paths.is_empty() {
        (vec![root.join("docs/guide")], true)
    } else {
        (paths, false)
    };

    let mut findings = Vec::new();
    let mut pages = Vec::new();

    for path in &scanned {
        if !path.exists() {
            bail!("documentation path does not exist: {}", path.display());
        }
        let mut files = Vec::new();
        collect_markdown(path, &mut files)?;
        if files.is_empty() && default_guide {
            bail!("no documentation pages under {}", path.display());
        }
        for file in files {
            if let Some(facts) = analyze_page(&root, &file, &glossary, &mut findings) {
                pages.push(facts);
            }
        }
    }

    check_language_coverage(&pages, &mut findings);
    check_template_drift(&root, &mut findings)?;

    findings.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));

    let compiled = findings_compiled_count();
    if findings.is_empty() {
        println!(
            "docs-lint: OK — {} page(s), {compiled} example(s) compiled",
            pages.len()
        );
        return Ok(ExitCode::SUCCESS);
    }

    for finding in &findings {
        eprintln!(
            "{}:{}: {}: {}",
            finding.path.display(),
            finding.line,
            finding.rule,
            finding.message
        );
    }
    eprintln!(
        "docs-lint: FAIL — {} finding(s) across {} page(s)",
        findings.len(),
        pages.len()
    );
    Ok(ExitCode::FAILURE)
}

/// Number of complete examples compiled during the run (a process-global so
/// the reporting tail can stay a plain function; the gate is single-threaded).
fn findings_compiled_count() -> usize {
    COMPILED.with(|count| count.get())
}

thread_local! {
    static COMPILED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn bump_compiled() {
    COMPILED.with(|count| count.set(count.get() + 1));
}

fn collect_markdown(path: &Path, out: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    if path.is_file() {
        if path.extension().is_some_and(|ext| ext == "md") {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(path)
        .with_context(|| format!("cannot read directory {}", path.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for entry in entries {
        collect_markdown(&entry, out)?;
    }
    Ok(())
}

fn analyze_page(
    root: &Path,
    path: &Path,
    glossary: &Glossary,
    findings: &mut Vec<Finding>,
) -> Option<PageFacts> {
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            findings.push(Finding::new(
                path,
                1,
                "CM0",
                format!("cannot read page: {error}"),
            ));
            return None;
        }
    };

    let (frontmatter, body, body_start) = match split_frontmatter(&source) {
        Ok(parsed) => parsed,
        Err(message) => {
            findings.push(Finding::new(path, message.line, "CM2", message.message));
            return None;
        }
    };

    let facts = check_frontmatter(root, path, &frontmatter, body, findings);

    let structure = scan_structure(body, body_start);
    let page_type = facts.as_ref().map(|facts| facts.page_type.clone());
    if let Some(page_type) = page_type.as_deref() {
        check_headings(path, page_type, &structure.headings, findings);
    }
    check_fences(root, path, &structure, findings);

    let prose = prose_lines(body, body_start, &structure);
    if let Some(page_type) = page_type.as_deref() {
        if matches!(page_type, "overview" | "tutorial" | "how-to" | "concept") {
            check_implementation_vocabulary(path, &prose, glossary, findings);
        }
    }
    check_history(path, &prose, findings);
    check_terminology(path, &prose, glossary, page_type.as_deref(), findings);

    facts
}
