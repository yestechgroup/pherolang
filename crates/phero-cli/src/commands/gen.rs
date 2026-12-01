//! `pherolang gen`: code generation from compiled models — Rust model code,
//! JSON Schema, Cedar policies, and per-agent tool manifests.

use std::process::ExitCode;

use phero_driver::{compile_actors_str, compile_cmmn_str};

use crate::inputs::{
    compile_sources, expand_inputs, is_actor_file, is_cmmn_file, read_actor_pair, read_cmmn_pair,
    read_sources,
};
use crate::report::{report_actor_diagnostics, report_cmmn_diagnostics, report_multi_diagnostics};
use crate::GenTarget;
use crate::SchemaProfile;

pub(crate) fn run(target: GenTarget) -> anyhow::Result<ExitCode> {
    match target {
        GenTarget::Rust { files, out } => {
            let files = expand_inputs(&files)?;
            let sources = read_sources(&files)?;
            let (compilation, sigil_sources) = compile_sources(&sources)?;
            report_multi_diagnostics(
                &sources,
                &sigil_sources.sources,
                &compilation.diagnostics,
                &compilation.sigil_diagnostics,
            );
            let Some(model) = compilation.model else {
                return Ok(ExitCode::FAILURE);
            };
            phero_backend_rust::generate_to_dir(&model, &out)?;
            println!("generated Rust model code into {}", out.display());
            Ok(ExitCode::SUCCESS)
        }
        GenTarget::JsonSchema {
            files,
            profile,
            out,
        } => {
            let files = expand_inputs(&files)?;
            let sources = read_sources(&files)?;
            let (compilation, sigil_sources) = compile_sources(&sources)?;
            report_multi_diagnostics(
                &sources,
                &sigil_sources.sources,
                &compilation.diagnostics,
                &compilation.sigil_diagnostics,
            );
            let Some(model) = compilation.model else {
                return Ok(ExitCode::FAILURE);
            };
            let profile = match profile {
                SchemaProfile::Wire => phero_backend_jsonschema::Profile::Wire,
                SchemaProfile::Api => phero_backend_jsonschema::Profile::Api,
            };
            phero_backend_jsonschema::generate_to_dir(&model, profile, &out)?;
            println!("generated JSON Schema into {}", out.display());
            Ok(ExitCode::SUCCESS)
        }
        GenTarget::Cedar { files, out } => {
            let files = expand_inputs(&files)?;
            let (actor_files, case_files): (Vec<_>, Vec<_>) =
                files.iter().partition(|file| is_actor_file(file));
            let cases_only = case_files.iter().all(|file| is_cmmn_file(file));
            if actor_files.len() == 1 && cases_only {
                let pair = read_actor_pair(actor_files[0])?;
                let compilation = compile_actors_str(&pair.path, &pair.source, pair.inputs());
                report_actor_diagnostics(&pair, &compilation);
                let Some(actor_model) = compilation.model else {
                    return Ok(ExitCode::FAILURE);
                };
                let Some(domain_model) = compilation.domains_model else {
                    return Ok(ExitCode::FAILURE);
                };
                // The case layer (pherolang#468): every `.cmmn` given next
                // to the `.actor` joins one `Cases` policy set, authorized
                // against the same actor model.
                let mut cases = phero_ir::cmmn::CmmnModel::new();
                let mut failed = false;
                for file in &case_files {
                    let case_pair = read_cmmn_pair(file, None)?;
                    let compiled =
                        compile_cmmn_str(&case_pair.path, &case_pair.source, case_pair.inputs());
                    report_cmmn_diagnostics(&case_pair, &compiled);
                    match compiled.model {
                        Some(model) => cases.cases.extend(model.cases),
                        None => failed = true,
                    }
                }
                if failed {
                    return Ok(ExitCode::FAILURE);
                }
                let mut generated = phero_backend_cedar::generate(&actor_model, &domain_model)?;
                generated.extend(phero_backend_cedar::generate_cases(&actor_model, &cases)?);
                phero_backend_common::write_files(&generated, &out)?;
                println!("generated Cedar policies and schema into {}", out.display());
                Ok(ExitCode::SUCCESS)
            } else {
                let sources = read_sources(&files)?;
                let (compilation, sigil_sources) = compile_sources(&sources)?;
                report_multi_diagnostics(
                    &sources,
                    &sigil_sources.sources,
                    &compilation.diagnostics,
                    &compilation.sigil_diagnostics,
                );
                let Some(model) = compilation.model else {
                    return Ok(ExitCode::FAILURE);
                };
                let files = phero_backend_cedar::generate_for_model(&model)?;
                std::fs::create_dir_all(&out)?;
                for (relative, contents) in &files {
                    std::fs::write(out.join(relative), contents)?;
                }
                println!("generated Cedar policies and schema into {}", out.display());
                Ok(ExitCode::SUCCESS)
            }
        }
        GenTarget::Tools { files } => {
            let files = expand_inputs(&files)?;
            if files.len() == 1 && is_actor_file(&files[0]) {
                let pair = read_actor_pair(&files[0])?;
                let compilation = compile_actors_str(&pair.path, &pair.source, pair.inputs());
                report_actor_diagnostics(&pair, &compilation);
                let Some(actor_model) = compilation.model else {
                    return Ok(ExitCode::FAILURE);
                };
                print_tool_manifests(&actor_model)?;
            } else {
                let sources = read_sources(&files)?;
                let (compilation, sigil_sources) = compile_sources(&sources)?;
                report_multi_diagnostics(
                    &sources,
                    &sigil_sources.sources,
                    &compilation.diagnostics,
                    &compilation.sigil_diagnostics,
                );
                let Some(model) = compilation.model else {
                    return Ok(ExitCode::FAILURE);
                };
                let mut actor_model = phero_ir::ActorModel::new();
                for package in &model.packages {
                    for actors in &package.actors {
                        actor_model.blocks.push(actors.clone());
                    }
                }
                print_tool_manifests(&actor_model)?;
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Prints the per-agent tool manifests of a compiled actor model as a
/// single pretty JSON document to stdout.
fn print_tool_manifests(actor_model: &phero_ir::ActorModel) -> anyhow::Result<()> {
    let document = phero_driver::manifest::ToolManifestDocument {
        agents: phero_driver::manifest::agent_tool_manifests(actor_model),
    };
    println!("{}", document.to_json_pretty()?);
    Ok(())
}
