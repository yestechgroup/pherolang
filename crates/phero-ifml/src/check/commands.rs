//! The command output pass: every `output:` property on an instantiated
//! command names a builtin [`CommandOutput`] kind (`E0112`).
//!
//! Domain-independent, so it runs with every entry point (`domains: None`
//! included): the vocabulary is presentation semantics the control/route
//! manifest carries as a typed field, and a checker error gates manifest
//! emission — a `Custom` kind can therefore never reach a manifest.

use phero_diagnostics::Diagnostic;
use phero_ir::ifml::CommandOutput;

use crate::resolve::IfmlCompilation;

use super::reachability::{instantiated_modules, site_is_instantiated};
use super::E_UNKNOWN_COMMAND_OUTPUT;

/// Reports every [`OutputSite`](crate::index::OutputSite) on the app's
/// surface (the entry file, plus instantiated module bodies — the
/// reachability rule the other domain-independent passes share) whose
/// value is not a bare builtin identifier.
pub(super) fn check_command_outputs(
    compilation: &IfmlCompilation,
) -> Vec<(String, Diagnostic<&'static str>)> {
    let index = &compilation.index;
    let reached = instantiated_modules(index);
    let expected = CommandOutput::ALL
        .iter()
        .map(CommandOutput::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let mut diags = Vec::new();
    for site in &index.output_sites {
        if !site_is_instantiated(&reached, site.file, site.value_span) {
            continue;
        }
        let message = match &site.output {
            Some(CommandOutput::Custom(word)) => format!(
                "command '{}': unknown output kind '{word}' — expected one of {expected}",
                site.command
            ),
            Some(_) => continue,
            None => format!(
                "command '{}': output must be an identifier, found '{}' — expected one of {expected}",
                site.command, site.written
            ),
        };
        diags.push((
            index.files[site.file].path.clone(),
            Diagnostic::error(message, Some((site.value_span.0..site.value_span.1).into()))
                .with_code(E_UNKNOWN_COMMAND_OUTPUT),
        ));
    }
    diags
}
