//! The command passes, for the `output:` kind and the input bodies.
//!
//! The output pass (pherolang#514): a command's `output:` is a
//! closed vocabulary that the manifest carries to CLI generators, so an
//! unknown kind is an error (`E0112`). Lowering extracts an identifier
//! into [`CommandOutput`] (an unknown word becomes `Custom`) and leaves any
//! other value shape in the property bag; both residues are named here.
//!
//! The input pass (pherolang#537): an argument, option, or prompt body
//! carries one string `description:` and nothing else (`E0113`).
//!
//! Both are structural — they need no domain union, so they run on every
//! check, like the interaction and lint passes.

use phero_diagnostics::Diagnostic;
use phero_ir::ifml::{CommandDeclaration, CommandOutput, ValueExpression};

use crate::index::NamedSite;
use crate::resolve::IfmlCompilation;

use super::{render_value, E_INVALID_COMMAND_INPUT, E_UNKNOWN_COMMAND_OUTPUT};

/// Walks the main file's commands (subcommands included) and names every
/// `output:` that is not a builtin kind written as a bare identifier.
pub(super) fn check_command_outputs(
    compilation: &IfmlCompilation,
) -> Vec<(String, Diagnostic<&'static str>)> {
    let index = &compilation.index;
    let path = index.files[0].path.clone();
    // Lowering records command sites pre-order (a command, then its
    // subcommands), the order `walk` visits them in.
    let mut sites = index.commands.iter().filter(|site| site.file == 0);
    let mut diags = Vec::new();
    let mut names = Vec::new();
    for command in &compilation.model.commands {
        walk(command, &mut names, &mut sites, &path, &mut diags);
    }
    diags
}

/// Names every property in a main-file input body that is not its one
/// string `description:`.
pub(super) fn check_command_inputs(
    compilation: &IfmlCompilation,
) -> Vec<(String, Diagnostic<&'static str>)> {
    let index = &compilation.index;
    let mut diags = Vec::new();
    for site in index.command_inputs.iter().filter(|site| site.file == 0) {
        let mut described = false;
        for property in &site.properties {
            let is_description = property.key == "description";
            let detail = match &property.value {
                _ if !is_description => format!(
                    "unknown property '{}' (only `description:` is allowed)",
                    property.key
                ),
                _ if described => "`description:` is written twice".to_string(),
                ValueExpression::String(_) => {
                    described = true;
                    continue;
                }
                value => {
                    described = true;
                    format!(
                        "`description:` must be a string, found '{}'",
                        render_value(value)
                    )
                }
            };
            let message = format!(
                "{} '{}' of command '{}': {detail}",
                site.kind.as_str(),
                site.name,
                site.command
            );
            let (start, end) = property.span.unwrap_or(site.name_span);
            let mut diagnostic = Diagnostic::error(message, Some((start..end).into()))
                .with_code(E_INVALID_COMMAND_INPUT);
            if !is_description {
                diagnostic = diagnostic.with_suggestion(&property.key, ["description"]);
            }
            diags.push((index.files[0].path.clone(), diagnostic));
        }
    }
    diags
}

fn walk<'a>(
    command: &CommandDeclaration,
    names: &mut Vec<String>,
    sites: &mut impl Iterator<Item = &'a NamedSite>,
    path: &str,
    diags: &mut Vec<(String, Diagnostic<&'static str>)>,
) {
    names.push(command.name.clone());
    let site = sites.next();
    if let Some(detail) = output_problem(command) {
        let span = site
            .filter(|site| site.name == command.name)
            .map(|site| (site.name_span.0..site.name_span.1).into());
        diags.push((
            path.to_string(),
            Diagnostic::error(format!("command '{}': {detail}", names.join(" ")), span)
                .with_code(E_UNKNOWN_COMMAND_OUTPUT),
        ));
    }
    for subcommand in &command.subcommands {
        walk(subcommand, names, sites, path, diags);
    }
    names.pop();
}

/// The diagnostic detail for a command's `output:`, if it is not a builtin
/// kind written as a bare identifier.
fn output_problem(command: &CommandDeclaration) -> Option<String> {
    if let Some(CommandOutput::Custom(kind)) = &command.output {
        return Some(format!(
            "unknown command output kind '{kind}' (expected {})",
            expected()
        ));
    }
    let property = command
        .properties
        .iter()
        .find(|property| property.key == "output")?;
    Some(format!(
        "command output must be a bare identifier ({}), found '{}'",
        expected(),
        render_value(&property.value)
    ))
}

/// `table, details, json or none` — rendered from the IR's own table.
fn expected() -> String {
    let words: Vec<&str> = CommandOutput::ALL
        .iter()
        .map(CommandOutput::as_str)
        .collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => words.join(""),
    }
}
