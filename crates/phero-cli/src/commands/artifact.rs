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
    let previous = match &against {
        Some(old) => Some(load_against(old)?),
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
                if let Some(previous) = &previous {
                    let compatible = match previous {
                        Against::Cases(old_cases) => {
                            let new_cases = cases_of(kind, &text).map_err(|message| {
                                anyhow::anyhow!("{}: {message}", file.display())
                            })?;
                            report_compatibility(file, old_cases, &new_cases)
                        }
                        Against::Events(old_events) => {
                            let new_events = events_of(kind, &text).map_err(|message| {
                                anyhow::anyhow!("{}: {message}", file.display())
                            })?;
                            report_event_compatibility(file, old_events, &new_events)
                        }
                    };
                    if !compatible {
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
        _ => Err(AGAINST_KINDS.to_string()),
    }
}

/// What `--against` compares: cases (a `.cmmn` case artifact or a `.ddd`
/// design's owned cases, CM7) or an event contract (pherolang#462).
const AGAINST_KINDS: &str = "`--against` compares cases or event contracts: check a `.cmmn` \
                             case artifact, a `.ddd` design artifact, or an `.evt` event-contract \
                             artifact against one of the same family";

/// The `--against` artifact's comparable content.
enum Against {
    /// The previous cases.
    Cases(Vec<phero_ir::cmmn::CaseDef>),
    /// The previous event contract.
    Events(phero_ir::events::EventModel),
}

/// The event contract an artifact carries (pherolang#462).
fn events_of(
    kind: artifact_check::ArtifactKind,
    text: &str,
) -> Result<phero_ir::events::EventModel, String> {
    match kind {
        artifact_check::ArtifactKind::EventModel => {
            phero_ir::events::EventModel::from_json(text).map_err(|error| error.to_string())
        }
        _ => Err(AGAINST_KINDS.to_string()),
    }
}

/// Reads and classifies the `--against` artifact: an event contract, or
/// the cases a case/design artifact carries.
fn load_against(file: &Path) -> anyhow::Result<Against> {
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
    let comparable = if kind == artifact_check::ArtifactKind::EventModel {
        events_of(kind, &text).map(Against::Events)
    } else {
        cases_of(kind, &text).map(Against::Cases)
    };
    comparable.map_err(|message| anyhow::anyhow!("{}: {message}", file.display()))
}

/// Prints the event-contract compatibility report of `new` against `old`
/// (`phero_driver::event_compat::report`, pherolang#462) — info lines on
/// stdout, errors on stderr naming the file. Returns `false` when the
/// report is incompatible (an EVC4/EVC5 violation or a removed published
/// event).
fn report_event_compatibility(
    file: &Path,
    old: &phero_ir::events::EventModel,
    new: &phero_ir::events::EventModel,
) -> bool {
    use phero_driver::event_compat::{report, ReportLine};
    let report = report(old, new);
    for line in &report.lines {
        match line {
            ReportLine::Info(text) => println!("{text}"),
            ReportLine::Error(text) => eprintln!("error: {}: {text}", file.display()),
        }
    }
    report.compatible
}

/// Prints the compatibility report of `new` against `old` (CM7): the text
/// is `phero_backend_cmmn::compat::report`'s (pherolang#471) — info lines
/// on stdout, errors on stderr naming the file. Returns `false` when the
/// report is incompatible (a CV6/CV7 violation or a removed case).
fn report_compatibility(
    file: &Path,
    old: &[phero_ir::cmmn::CaseDef],
    new: &[phero_ir::cmmn::CaseDef],
) -> bool {
    use phero_backend_cmmn::compat::{report, ReportLine};
    let report = report(old, new);
    for line in &report.lines {
        match line {
            ReportLine::Info(text) => println!("{text}"),
            ReportLine::Error(text) => eprintln!("error: {}: {text}", file.display()),
        }
    }
    report.compatible
}
