//! phero-driver — the compiler driver for [pherolang](crate).
//!
//! The driver ties together the three compilation stages:
//!
//! 1. **Parsing** — [`phero_syntax::parse`] turns `.mox` source text into a
//!    spanned AST (fault-tolerantly; errors are recovered).
//! 2. **Resolution & validation** — names are resolved within the file's
//!    single package, and semantic rules are enforced (see the diagnostics
//!    produced by this crate).
//! 3. **Lowering** — a resolved model is translated into the Core IR
//!    ([`phero_ir::Model`]), a versioned, JSON-serializable artifact.
//!
//! All stages are memoized with [salsa] so editors and language tools can
//! recompile incrementally as inputs change.
//!
//! # Quick start
//!
//! ```
//! let source = "package demo\n\nclass Book { String title }";
//! let compilation = phero_driver::compile_str("book.mox", source, &phero_driver::DomainImports::default());
//! assert!(compilation.diagnostics.is_empty());
//! let model = compilation.model.unwrap();
//! assert_eq!(model.packages[0].classes[0].name, "Book");
//! ```
//!
//! [pherolang]: https://github.com/yestechgroup/pherolang
//! [salsa]: https://crates.io/crates/salsa

pub mod applications;
pub(crate) mod cmmn;
pub(crate) mod conditions;
mod ddd;
pub(crate) mod deploy;
pub mod diagnostic;
pub(crate) mod dmn;
pub(crate) mod engine_common;
pub mod event_compat;
pub(crate) mod events;
pub mod expression_types;
pub mod graph;
pub mod host_fs;
pub(crate) mod integrity;
pub(crate) mod lower;
pub mod machines;
pub mod manifest;
pub mod navigation;
pub(crate) mod pipeline;
pub mod project;
pub mod rune;
pub mod surface;
pub(crate) mod usecases;
pub mod workspace_imports;

pub use deploy::{is_platform_capability, platform_capability_targets, PLATFORM_CAPABILITIES};
pub use diagnostic::{render, Diagnostic, DiagnosticCode, Severity};
pub use inputs::CompileInputs;
pub use integrity::check_integrity;
pub use navigation::{
    DefId, Definition, FeatureSymbolKind, Lookup, NavigationIndex, Reference, SymbolKind,
};
pub use project::{
    compile_actor_imports, compile_decision_imports, compile_domain_union, gather_case_imports,
    gather_deploy_imports, gather_domain_sources, gather_ifml_project, gather_usecase_imports,
    ActorImport, CmmnBuckets, DecisionImport, DeployPairs, IfmlProject, UcBuckets,
};

/// Byte-offset span into the source text.
pub use phero_syntax::Span;

mod compilation;
pub mod coverage;
mod entry;
pub(crate) mod imports;
pub(crate) mod inputs;
pub(crate) mod intents;
mod session;
mod union;

pub use compilation::{
    ActorCompilation, CmmnCompilation, Compilation, Compiled, DddCompilation, DeployCompilation,
    DmnCompilation, EventCompilation, IntentCompilation, MultiCompilation, UseCaseCompilation,
};
pub use ddd::domain_fingerprint;
pub use entry::ddd::DddFragment;
pub use entry::{
    compile, compile_actors, compile_actors_str, compile_cmmn, compile_cmmn_str, compile_ddd,
    compile_ddd_app_str, compile_ddd_str, compile_deploy_str, compile_dmn, compile_dmn_str,
    compile_evt, compile_evt_str, compile_files, compile_intent, compile_intent_str, compile_str,
    compile_usecase, compile_usecase_str, compile_with_imports,
};
pub use imports::{
    DomainImports, MachineSources, RuneImports, SchemaImports, VocabDir, VocabImports,
};
pub use intents::IntentLinkSite;
pub use session::{
    parse_actors_query, parse_cmmn_query, parse_ddd_query, parse_deploy_query, parse_dmn_query,
    parse_evt_query, parse_intent_query, parse_query, parse_usecase_query, Database,
    DeployParseOutput, DmnParseOutput, IntentParseOutput, ParseOutput, SourceFile,
};
pub use surface::SurfaceKind;
pub(crate) use union::import_matches;
