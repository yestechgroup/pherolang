//! File selection for `import rune` and the standalone compile unit (the
//! module contract's rules 1–4): the candidate pool, its parse, and the
//! namespace closure.

use std::collections::HashSet;

use phero_diagnostics::domain::E_IMPORTED_FILE_NOT_PROVIDED;
use phero_rune_model::ModelFile;
use phero_syntax::ast as mox;
use phero_syntax::Span;

use super::diagnostics::rune_diagnostic;
use crate::diagnostic::Diagnostic;

/// A parsed candidate of the pool: its mox path, its entry key (the tag for
/// its diagnostics), its text (duplicate recognition), and the sigil model
/// when it parsed.
pub(crate) struct Candidate {
    pub(crate) mox_path: String,
    pub(crate) key: String,
    pub(crate) text: String,
    pub(crate) file: Option<ModelFile>,
    pub(crate) diagnostics: Vec<(String, Diagnostic)>,
}

/// The namespace closure of `seeds` over `candidates` (rule 3): each seed
/// is selected in order, then every candidate whose namespace is in the
/// frontier joins, transitively, until nothing changes. Returns the
/// selected candidate indices in selection order.
pub(crate) fn close(candidates: &[Candidate], seeds: &[usize]) -> Vec<usize> {
    let mut frontier: Vec<String> = Vec::new();
    let mut selected: Vec<usize> = Vec::new();
    let mut seen_files: HashSet<(String, String)> = HashSet::new();
    for &index in seeds {
        select(
            index,
            candidates,
            &mut frontier,
            &mut selected,
            &mut seen_files,
        );
    }
    let mut changed = true;
    while changed {
        changed = false;
        for index in 0..candidates.len() {
            if selected.contains(&index) {
                continue;
            }
            let Some(file) = &candidates[index].file else {
                continue;
            };
            if frontier.contains(&file.namespace)
                && select(
                    index,
                    candidates,
                    &mut frontier,
                    &mut selected,
                    &mut seen_files,
                )
            {
                changed = true;
            }
        }
    }
    selected
}

/// Every candidate selected as given, in order (the exact selection): the
/// same duplicate rule as [`close`], with no closure.
pub(crate) fn exact(candidates: &[Candidate]) -> Vec<usize> {
    let mut frontier: Vec<String> = Vec::new();
    let mut selected: Vec<usize> = Vec::new();
    let mut seen_files: HashSet<(String, String)> = HashSet::new();
    for index in 0..candidates.len() {
        select(
            index,
            candidates,
            &mut frontier,
            &mut selected,
            &mut seen_files,
        );
    }
    selected
}

/// Adds one candidate to the selected set when its file parsed and its
/// (namespace, text) pair was not selected before; extends the namespace
/// frontier with its own namespace and everything it imports. Returns
/// whether the candidate was newly selected.
fn select(
    index: usize,
    candidates: &[Candidate],
    frontier: &mut Vec<String>,
    selected: &mut Vec<usize>,
    seen_files: &mut HashSet<(String, String)>,
) -> bool {
    let candidate = &candidates[index];
    let Some(file) = &candidate.file else {
        return false; // parse errors are reported once selected
    };
    if !seen_files.insert((file.namespace.clone(), candidate.text.clone())) {
        return false; // duplicate of an already-selected file
    }
    if !frontier.contains(&file.namespace) {
        frontier.push(file.namespace.clone());
    }
    for namespace in imported_namespaces(file) {
        if !frontier.contains(&namespace) {
            frontier.push(namespace);
        }
    }
    selected.push(index);
    true
}

/// The `imported rune '<path>' was not provided` error, mirroring the
/// schema-import wording. Content is provided by the host: the CLI reads the
/// rosetta files next to the model; embedded callers pass them through
/// `RuneImports`.
pub(crate) fn not_provided(decl: &mox::ImportSchemaDecl) -> Diagnostic {
    Diagnostic::error(
        format!("imported rune '{}' was not provided", decl.path),
        Some(decl.span),
    )
    .numbered(E_IMPORTED_FILE_NOT_PROVIDED)
    .with_help(
        "import rune content is provided by the host: the CLI reads the .rosetta files \
         next to the model; embedded callers pass them through RuneImports",
    )
}

/// Parses one pool candidate, mapping sigil's syntax diagnostics (spans are
/// byte offsets into the rosetta text, like ours).
pub(crate) fn parse_candidate(mox_path: &str, key: &str, text: &str) -> Candidate {
    let source = phero_rune_model::SourceFile::new(key.to_string(), text.to_string());
    let (unit, diags) = phero_rune_resolve::syntax::parse(&source);
    let diagnostics: Vec<(String, Diagnostic)> = diags
        .iter()
        .map(|diagnostic| {
            let span = Span::from(diagnostic.span.start..diagnostic.span.end);
            (
                key.to_string(),
                rune_diagnostic(
                    diagnostic.severity,
                    &diagnostic.code,
                    &diagnostic.message,
                    Some(span),
                ),
            )
        })
        .collect();
    let file = unit
        .as_ref()
        .map(|unit| phero_rune_resolve::syntax::lower(key, unit));
    Candidate {
        mox_path: mox_path.to_string(),
        key: key.to_string(),
        text: text.to_string(),
        file,
        diagnostics,
    }
}

/// The namespaces a rosetta file imports: a wildcard `import a.b.*` and a
/// single-element `import a.b.C` both contribute namespace `a.b`.
pub(crate) fn imported_namespaces(file: &ModelFile) -> Vec<String> {
    file.imports
        .iter()
        .map(|import| {
            let trimmed = import.imported_namespace.trim_end_matches(".*");
            match trimmed.rsplit_once('.') {
                Some((namespace, _)) if !import.wildcard => namespace.to_string(),
                _ => trimmed.to_string(),
            }
        })
        .collect()
}
