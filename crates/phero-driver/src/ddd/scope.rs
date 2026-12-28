//! The read-only context the lowering stages share.
//!
//! A stage takes one of these scopes, the mutable [`Registries`] it feeds,
//! and the diagnostics sink — never the inputs one by one. A stage that
//! needs another input adds a field here instead of a parameter everywhere.
//!
//! [`Registries`]: super::Registries

use phero_ir::events::EventModel;
use phero_syntax::ast as dsl;

use crate::lower::DomainPackage;

use super::dtos::DesignPrep;
use super::errors::ErrorTable;
use super::machines::{MachineReference, MachineScopes};

/// What every stage of one application's compile reads: the design source,
/// the imported domains, and the tables the pre-passes built.
#[derive(Clone, Copy)]
pub(crate) struct DesignScope<'s> {
    /// The design source text the AST's spans slice.
    pub(crate) source: &'s str,
    /// The imported domains' namespaces.
    pub(crate) packages: &'s [DomainPackage],
    /// The preferred resolution scope for bare names (rule 1).
    pub(crate) base: Option<&'s str>,
    /// The fully lowered union; `None` unless every domain lowered, and the
    /// feature-level checks defer then.
    pub(crate) union: Option<&'s phero_ir::Model>,
    /// The shared expression context over `union`; `None` under the same
    /// deferral.
    pub(crate) context: Option<&'s phero_expr::TypeContext>,
    /// The application-wide DTO names and entity-designed classes.
    pub(crate) prep: &'s DesignPrep,
    /// The declared error vocabulary (DD7).
    pub(crate) error_table: &'s ErrorTable,
    /// The provided `.evt` contracts.
    pub(crate) events: &'s [(String, EventModel)],
    /// The resolved machine references (issue pherolang#388).
    pub(crate) externals: &'s [MachineReference],
}

/// One module of the application, with its machine scopes.
#[derive(Clone, Copy)]
pub(crate) struct ModuleScope<'a, 's> {
    pub(crate) design: DesignScope<'s>,
    pub(crate) module: &'a dsl::DddModule,
    pub(crate) machines: &'s MachineScopes,
}
