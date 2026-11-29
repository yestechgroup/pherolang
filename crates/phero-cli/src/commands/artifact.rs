//! `pherolang artifact check`: validate wire-format artifacts without the
//! originating model.
//!
//! With one or more `--domain <domain.json>` artifacts, a DDD design's
//! `domainFingerprint` is compared against the fingerprint computed over
//! those models (DF1, issue pherolang#324): a stale pair is refused before
//! generation.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::artifact_check;

pub(crate) fn check(
    files: Vec<PathBuf>,
    domain_files: Vec<PathBuf>,
    against: Option<PathBuf>,
) -> anyhow::Result<ExitCode> {
    if files.is_empty() {
        anyhow::bail!("no input files");
    }
    let old_cases = match &against {
        Some(old) => Some(load_cases(old)?),
        None => None,
    };
    let expected = load_domain_fingerprint(&domain_files)?;
    let mut failed = false;
    for file in &files {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("error: cannot read {}: {error}", file.display());
                failed = true;
                continue;
            }
        };
        match artifact_check::check_str(&file.display().to_string(), &text) {
            Ok(kind) => {
                if let Some(expected) = &expected {
                    if kind == artifact_check::ArtifactKind::DddModel {
                        match phero_ir::ddd::DddModel::from_json(&text) {
                            Ok(model) => {
                                if let Err(violation) =
                                    phero_backend_ddd::check_pairing(&model, expected)
                                {
                                    eprintln!("error: {}: {violation}", file.display());
                                    failed = true;
                                    continue;
                                }
                            }
                            Err(error) => {
                                // `check_str` already accepted the document,
                                // so this is a reader/checker divergence.
                                eprintln!("error: {}: {error}", file.display());
                                failed = true;
                                continue;
                            }
                        }
                    }
                }
                if let Some(old_cases) = &old_cases {
                    let new_cases = cases_of(kind, &text)
                        .map_err(|message| anyhow::anyhow!("{}: {message}", file.display()))?;
                    if !report_compatibility(file, old_cases, &new_cases) {
                        failed = true;
                        continue;
                    }
                }
                println!("OK {}", file.display());
            }
            Err(errors) => {
                for error in errors {
                    eprintln!("error: {error}");
                }
                failed = true;
            }
        }
    }
    if failed {
        Ok(ExitCode::FAILURE)
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

/// Reads the supplied domain artifacts and computes the fingerprint a
/// design must have been compiled against. No `--domain` files means no
/// pairing check (the artifact-only contract still requires the field).
fn load_domain_fingerprint(
    domain_files: &[PathBuf],
) -> anyhow::Result<Option<phero_ir::ddd::DomainFingerprint>> {
    if domain_files.is_empty() {
        return Ok(None);
    }
    let mut models = Vec::with_capacity(domain_files.len());
    for file in domain_files {
        models.push(read_domain_model(file)?);
    }
    Ok(Some(phero_driver::domain_fingerprint(&models)))
}

fn read_domain_model(file: &Path) -> anyhow::Result<phero_ir::Model> {
    let text = std::fs::read_to_string(file).map_err(|error| {
        anyhow::anyhow!("cannot read domain artifact {}: {error}", file.display())
    })?;
    phero_ir::Model::from_json(&text)
        .map_err(|error| anyhow::anyhow!("{} is not a domain artifact: {error}", file.display()))
}

/// The cases an artifact carries (CM7): a `.cmmn` case artifact's cases, or
/// a design artifact's owned cases (`modules[].cases[]`, CM1).
fn cases_of(
    kind: artifact_check::ArtifactKind,
    text: &str,
) -> Result<Vec<phero_ir::cmmn::CaseDef>, String> {
    match kind {
        artifact_check::ArtifactKind::CmmnModel => phero_ir::cmmn::CmmnModel::from_json(text)
            .map(|model| model.cases)
            .map_err(|error| error.to_string()),
        artifact_check::ArtifactKind::DddModel => phero_ir::ddd::DddModel::from_json(text)
            .map(|model| {
                model
                    .modules
                    .into_iter()
                    .flat_map(|module| module.cases.into_iter().map(|owned| owned.case))
                    .collect()
            })
            .map_err(|error| error.to_string()),
        _ => Err(
            "`--against` compares cases: check a `.cmmn` case artifact or a `.ddd` design \
             artifact"
                .to_string(),
        ),
    }
}

/// Reads and classifies the `--against` artifact, returning its cases.
fn load_cases(file: &Path) -> anyhow::Result<Vec<phero_ir::cmmn::CaseDef>> {
    let text = std::fs::read_to_string(file)
        .map_err(|error| anyhow::anyhow!("cannot read {}: {error}", file.display()))?;
    let kind = artifact_check::check_str(&file.display().to_string(), &text).map_err(|errors| {
        anyhow::anyhow!(
            "{}",
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;
    cases_of(kind, &text).map_err(|message| anyhow::anyhow!("{}: {message}", file.display()))
}

/// Prints the compatibility classification of every case of `new` against
/// the same-named case of `old` (CM7), one header line per case and one
/// indented line per difference; a case new in `new` is additive, a case
/// gone from it breaking. Returns `false` when a version rule (CV6/CV7)
/// fails.
fn report_compatibility(
    file: &Path,
    old: &[phero_ir::cmmn::CaseDef],
    new: &[phero_ir::cmmn::CaseDef],
) -> bool {
    use phero_backend_cmmn::compat::{check_versions, classify};
    let mut ok = true;
    let version = |version: &Option<String>| version.clone().unwrap_or_else(|| "-".to_string());
    for case in new {
        let Some(previous) = old.iter().find(|candidate| candidate.name == case.name) else {
            println!(
                "case {} (new, {}): additive",
                case.name,
                version(&case.version)
            );
            continue;
        };
        let classification = classify(previous, case);
        let verdict = match classification.impact() {
            None => "unchanged",
            Some(impact) => impact.label(),
        };
        println!(
            "case {} {} -> {}: {verdict}",
            case.name,
            version(&previous.version),
            version(&case.version)
        );
        for change in &classification.changes {
            println!(
                "  {} {}: {}",
                change.rule,
                change.impact.label(),
                change.detail
            );
        }
        if let Some(violation) = check_versions(&classification) {
            eprintln!(
                "error: {}: case '{}': {} ({})",
                file.display(),
                violation.case,
                violation.message,
                violation.rule
            );
            ok = false;
        }
    }
    for case in old {
        if !new.iter().any(|candidate| candidate.name == case.name) {
            println!(
                "case {} {} -> (removed): breaking",
                case.name,
                version(&case.version)
            );
            eprintln!(
                "error: {}: case '{}' was removed; running instances have no definition (CV1)",
                file.display(),
                case.name
            );
            ok = false;
        }
    }
    ok
}
