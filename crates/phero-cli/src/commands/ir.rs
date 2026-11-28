//! `pherolang ir`: compile inputs and emit the artifact as JSON.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::inputs::expand_inputs;

use phero_driver::SurfaceKind;

use super::pipeline::{compile_surface, emit_json, rune_model};

pub(crate) fn run(
    files: Vec<PathBuf>,
    out: Option<PathBuf>,
    expand: bool,
    exact: bool,
) -> anyhow::Result<ExitCode> {
    let files = expand_inputs(&files)?;
    if exact
        && !files.is_empty()
        && !files
            .iter()
            .all(|file| SurfaceKind::of_path(file) == Some(SurfaceKind::Rune))
    {
        anyhow::bail!("--exact applies to .rosetta inputs only");
    }
    if !files.is_empty()
        && files
            .iter()
            .all(|file| SurfaceKind::of_path(file) == Some(SurfaceKind::Rune))
    {
        return rune_ir(&files, out.as_deref(), exact);
    }
    let Some(outcome) = compile_surface(&files, None, expand)? else {
        return Ok(ExitCode::FAILURE);
    };
    emit_json(outcome.json, out.as_deref())?;
    Ok(ExitCode::SUCCESS)
}

/// `ir` over `.rosetta` inputs (RN10). A Rune model carries its own
/// resolution diagnostics (`diagnostics` in the `sigil-model/1` JSON), so it
/// is emitted whenever it resolves, and the command still exits 1 on an error.
/// Only a file that does not parse withholds the model. This is the former
/// `sigil model` contract the oracle comparison depends on.
fn rune_ir(
    files: &[PathBuf],
    out: Option<&std::path::Path>,
    exact: bool,
) -> anyhow::Result<ExitCode> {
    let (json, failed) = rune_model(files, exact)?;
    if let Some(json) = json {
        emit_json(json, out)?;
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}
