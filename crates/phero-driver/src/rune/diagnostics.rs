//! Diagnostics routing for `import rune` (the module contract's rule 4):
//! where each diagnostic belongs, and what a failure blocks.

use std::collections::BTreeSet;

use phero_ir as ir;
use phero_syntax::Span;

use crate::diagnostic::Diagnostic;
use crate::lower::DomainPackage;

/// Maps one Rune toolchain diagnostic (parse or resolution) to a Phero Lang
/// diagnostic: the registry code leads the message, the driver's
/// numeric-code convention (`E0450 malformed intent id …`), and the
/// severity carries over. Callers add their own help.
pub(crate) fn rune_diagnostic(
    severity: phero_rune_model::Severity,
    code: &impl std::fmt::Display,
    message: &str,
    span: Option<Span>,
) -> Diagnostic {
    let message = format!("{code} {message}");
    Diagnostic::new(severity, message, span)
}

/// Where an `import rune` diagnostic belongs.
#[derive(Debug, Clone)]
pub(crate) enum DiagnosticOrigin {
    /// An import-level diagnostic concerning the `.mox` file at `path`
    /// (a missing provider entry, a namespace collision anchored here):
    /// callers route it into that file's own diagnostics, where its
    /// severity blocks that file's model.
    DeclaringFile { path: String },
    /// A content diagnostic raised by the rosetta file at this key path:
    /// rosetta-keyed (rendered against the retained rosetta texts, not the
    /// domain's), and a namespace failure when its severity is an error.
    Content { path: String },
}

impl DiagnosticOrigin {
    /// The diagnostic's tag: the declaring `.mox` path for import-level
    /// diagnostics, the rosetta key path for content diagnostics. The
    /// single-file and multi-file pipelines surface these tags unchanged.
    pub(crate) fn tag(&self) -> &str {
        match self {
            DiagnosticOrigin::DeclaringFile { path } => path,
            DiagnosticOrigin::Content { path } => path,
        }
    }
}

/// The structured outcome of a compilation's `import rune` declarations:
/// what lowered, what failed, and where each diagnostic belongs. Callers
/// consume this instead of inferring ownership and routing at assembly
/// time.
pub(crate) struct ImportOutcome {
    /// The synthetic packages of the namespaces that lowered without
    /// errors, in emission order. Owned by [`ImportOutcome::owner`]: that
    /// `.mox` file's model carries them. Failed namespaces are already
    /// excluded, so a caller cannot attach their dropped content.
    pub(crate) packages: Vec<ir::Package>,
    /// The path of the `.mox` file whose model carries
    /// [`ImportOutcome::packages`]: the first file declaring an `import
    /// rune` (the same first-declared ownership the package declarations
    /// follow). `None` when no file declares one.
    pub(crate) owner: Option<String>,
    /// The successfully lowered namespaces as resolution packages, so
    /// `.mox` declarations resolve bare and qualified references into the
    /// synthetic packages. Failed namespaces are already excluded.
    pub(crate) namespaces: Vec<DomainPackage>,
    /// Every diagnostic with its structured origin.
    pub(crate) diagnostics: Vec<(DiagnosticOrigin, Diagnostic)>,
    /// The namespaces whose rosetta content produced error diagnostics. A
    /// namespace's files share its fate: its package is dropped, and a
    /// declaring file's model drops when its import targets the namespace.
    pub(crate) failed_namespaces: BTreeSet<String>,
    /// The named imports whose rosetta file failed to parse, keyed
    /// `(mox path, import path)`. A parse failure names no namespace, so
    /// only the declaring file's model drops.
    pub(crate) failed_imports: BTreeSet<(String, String)>,
    /// The namespace each parsed import targets: `(mox path, namespace)`
    /// per named import, in declaration order. A declaring file's model
    /// depends on its imports' namespaces.
    pub(crate) dependencies: Vec<(String, String)>,
}

impl ImportOutcome {
    /// Drains the diagnostics, each under its origin's
    /// [`tag`](DiagnosticOrigin::tag): the shape the single-file and
    /// multi-file pipelines surface.
    pub(crate) fn tagged_diagnostics(&mut self) -> Vec<(String, Diagnostic)> {
        std::mem::take(&mut self.diagnostics)
            .into_iter()
            .map(|(origin, diagnostic)| (origin.tag().to_string(), diagnostic))
            .collect()
    }

    /// `true` when the `.mox` file at `mox_path` depends on failed sigil
    /// content and must drop its model: one of its own imports' rosetta
    /// files failed to parse, or one of its imports targets a namespace
    /// whose lowering failed. Files whose imports all succeeded keep their
    /// models even when other namespaces failed.
    pub(crate) fn blocks(&self, mox_path: &str) -> bool {
        self.failed_imports.iter().any(|(path, _)| path == mox_path)
            || self.dependencies.iter().any(|(path, namespace)| {
                path == mox_path && self.failed_namespaces.contains(namespace)
            })
    }
}
