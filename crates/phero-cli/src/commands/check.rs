//! `pherolang check`: compile inputs and render diagnostics grouped per file.
//!
//! Directory batch mode runs two phases: the per-file project pipeline
//! (every file checked independently with its imports resolving map-first
//! from the snapshot), then the union integrity pass (pherolang#114) — the
//! standalone-compiled artifacts of every successful check are gathered
//! into import-connected applications and [`phero_driver::check_integrity`]
//! diagnoses the dangling cross-layer wiring each. An explicit list of
//! several files runs the same two phases over exactly those files, each
//! dispatched by its extension (pherolang#459) — its `.mox` files still
//! compile as one multi-package union; a list of only `.mox` (or only
//! `.rosetta`) files is that one model, with no project context.
//! Single-file mode has no union context and stays per-surface.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::inputs::{expand_check_inputs, expand_inputs};
use crate::project::Project;
use phero_driver::SurfaceKind;

use super::pipeline::compile_surface;

pub(crate) fn run(files: Vec<PathBuf>, deny_warnings: bool) -> anyhow::Result<ExitCode> {
    // Directory inputs enter project mode: one snapshot of every supported
    // surface under the directory, each file checked **independently**
    // (per-file pipeline) with its imports resolving map-first from the
    // snapshot and sibling artifacts reused lookup-before-compute.
    if files.iter().any(|file| file.is_dir()) {
        let expanded = expand_check_inputs(&files)?;
        return check_project(&expanded, &[], deny_warnings);
    }
    let files = expand_inputs(&files)?;
    if let [_, _, ..] = files.as_slice() {
        // An explicit list dispatches each file by its extension, as
        // directory mode does (pherolang#459) — never a silent `.mox` parse
        // of a non-`.mox` file. An unknown extension is refused by name.
        let unknown: Vec<String> = files
            .iter()
            .filter(|file| SurfaceKind::of_path(file).is_none())
            .map(|file| file.display().to_string())
            .collect();
        if !unknown.is_empty() {
            let supported = SurfaceKind::ALL
                .iter()
                .map(|surface| format!(".{}", surface.extension()))
                .collect::<Vec<_>>()
                .join(", ");
            anyhow::bail!(
                "cannot check {}: not a supported surface file (expected one of {supported})",
                unknown.join(", ")
            );
        }
        let all = |kind: SurfaceKind| {
            files
                .iter()
                .all(|file| SurfaceKind::of_path(file) == Some(kind))
        };
        // Several `.mox` (or several `.rosetta`) files keep compiling as one
        // model with no project context — the multi-package union.
        if !all(SurfaceKind::Mox) && !all(SurfaceKind::Rune) {
            // A mixed list is project mode over exactly the listed files:
            // the `.mox` files still form **one** union, every other file
            // checks on its own with its imports resolving map-first.
            let domains: Vec<PathBuf> = files
                .iter()
                .filter(|file| SurfaceKind::of_path(file) == Some(SurfaceKind::Mox))
                .cloned()
                .collect();
            return check_project(&files, &domains, deny_warnings);
        }
    }
    check_files(&files, None, deny_warnings).map(|(code, _)| code)
}

/// Project mode over `expanded` (a directory's scan, or an explicit mixed
/// list): the per-file pipeline against one snapshot, then the union
/// integrity pass. `domains` (a subset of `expanded`) is checked first as
/// **one** multi-package `.mox` union and skipped by the per-file loop;
/// directory mode passes none, checking each `.mox` on its own.
fn check_project(
    expanded: &[PathBuf],
    domains: &[PathBuf],
    deny_warnings: bool,
) -> anyhow::Result<ExitCode> {
    let mut project = Project::gather(expanded);
    let mut failed = 0usize;
    for (path, diagnostic) in project.ddd_tree_errors() {
        let source = project.source_of(&path).unwrap_or_default();
        eprint!(
            "{}",
            phero_driver::render(&path, source, std::slice::from_ref(&diagnostic))
        );
        failed += 1;
    }
    let mut checked_clean: std::collections::BTreeSet<String> = Default::default();
    let mut record = |outcome: anyhow::Result<(ExitCode, Vec<String>)>, files: usize| match outcome
    {
        Ok((ExitCode::SUCCESS, ok)) => checked_clean.extend(ok),
        Ok(_) => failed += files,
        Err(error) => {
            eprintln!("Error: {error:#}");
            failed += files;
        }
    };
    if !domains.is_empty() {
        record(
            check_files(domains, Some(&mut project), deny_warnings),
            domains.len(),
        );
    }
    for file in expanded {
        if domains.contains(file) || project.is_ddd_fragment(file) {
            // A union domain was checked above; a fragment is checked
            // through its root's merged compile, and the root reports `OK`
            // for it.
            continue;
        }
        record(
            check_files(
                std::slice::from_ref(file),
                Some(&mut project),
                deny_warnings,
            ),
            1,
        );
    }
    // Second phase — the union integrity pass (pherolang#114): the
    // standalone-compiled artifacts cluster into import-connected
    // applications and the cross-layer wiring is diagnosed per
    // application. The capability joins are the compiler's since
    // pherolang#128 (phase 1, spanned errors), so the pass's capability
    // findings survive only as the lint channel (warnings), and a
    // file phase 1 already failed stays quiet there. Quiet in the
    // common case; error-severity findings fail the batch — and with
    // `--deny-warnings`, warning-severity ones do too.
    let integrity_errors =
        super::integrity::run_union_pass(expanded, &checked_clean, deny_warnings)?;
    if failed > 0 {
        eprintln!("{failed} of {} files failed", expanded.len());
    }
    if integrity_errors > 0 {
        eprintln!("{integrity_errors} cross-surface integrity errors in the checked applications");
        return Ok(ExitCode::FAILURE);
    }
    if failed > 0 {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

/// The `check` tail over [`compile_surface`]: print `OK <path>` for every
/// compiling source and return the driver paths that compiled (the union
/// pass lint-channel suppression key); a `None` outcome means the
/// diagnostics were rendered. With `deny_warnings`, a compiling file whose
/// only findings are warnings fails too (its diagnostics are already
/// rendered) and prints no `OK` line.
fn check_files(
    files: &[PathBuf],
    project: Option<&mut Project>,
    deny_warnings: bool,
) -> anyhow::Result<(ExitCode, Vec<String>)> {
    let Some(outcome) = compile_surface(files, project, false)? else {
        return Ok((ExitCode::FAILURE, Vec::new()));
    };
    if deny_warnings && outcome.warnings > 0 {
        return Ok((ExitCode::FAILURE, Vec::new()));
    }
    for path in &outcome.ok {
        println!("OK {path}");
    }
    Ok((ExitCode::SUCCESS, outcome.ok))
}
