use serde::{Deserialize, Serialize};

use crate::ddd::{Design, ErrorDecl, SearchDef, Service};

/// The designed application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Application {
    /// Application name.
    pub name: String,
    /// The default domain package name for unqualified references (e.g.
    /// `"nz.example.library"`), when the design declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl Application {
    /// Creates an application without a base package.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            base: None,
        }
    }
}

/// A module of the application: a cohesive slice of services, designed
/// classes, and search definitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    /// Module name.
    pub name: String,
    /// Module-scoped error declarations (DD7), in declaration order. A
    /// module error is private: visible only inside this module. Additive;
    /// omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ErrorDecl>,
    /// Application services declared in this module, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<Service>,
    /// Class designs declared in this module, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub designs: Vec<Design>,
    /// Search definitions declared in this module, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub searches: Vec<SearchDef>,
    /// The `.cmmn` cases this module **owns** (CM1, pherolang#425, ADR
    /// 0014): compiled inside the design with the application's own designs
    /// in scope, in `case "<path>";` order and, within a file, declaration
    /// order. Additive; omitted when empty, so a case-less design is
    /// byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<OwnedCase>,
}

/// One owned case of a [`Module`] (CM1, pherolang#425): the case-artifact
/// shape ([`crate::cmmn::CaseDef`], resolved companions included) plus the
/// `case "<path>";` member it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedCase {
    /// The case file path **as written** in the `case "<path>";` member —
    /// a stable, host-independent identity.
    pub source: String,
    /// The case definition.
    pub case: crate::cmmn::CaseDef,
}

impl Module {
    /// Creates an empty module.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            errors: Vec::new(),
            services: Vec::new(),
            designs: Vec::new(),
            searches: Vec::new(),
            cases: Vec::new(),
        }
    }

    /// Chainable setter for the module-scoped error declarations (DD7).
    pub fn with_errors(mut self, errors: Vec<ErrorDecl>) -> Self {
        self.errors = errors;
        self
    }
}
