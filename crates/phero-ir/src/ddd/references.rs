use serde::{Deserialize, Serialize};

/// The kind of a resolved [`TargetRef`]: the declaration space the target
/// lives in.
///
/// Serializes as a bare lowercase string: `"service"`, `"repository"`,
/// `"search"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TargetKind {
    /// An application [`Service`](crate::ddd::Service).
    Service,
    /// A designed [`Repository`](crate::ddd::Repository).
    Repository,
    /// A [`SearchDef`](crate::ddd::SearchDef).
    Search,
}

/// A fully resolved target identity: what a loose name reference
/// ([`Service::dependencies`](crate::ddd::Service::dependencies),
/// [`Delegation::target`](crate::ddd::Delegation::target)) actually resolved to
/// at compile time (DD1, pherolang#298).
///
/// The authored name stays on the referring struct; this type is the
/// resolution beside it, so consumers need not re-derive the binding from
/// the artifact's module structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRef {
    /// The declaration space the target lives in.
    pub kind: TargetKind,
    /// The target's declaration identity — `<Application>.<module>.<Name>`
    /// (or `<module>.<Name>` when the design declares no application), the
    /// same name the semantic graph gives the declaration
    /// (`Library.catalogue.LoanService`).
    pub qualified_name: String,
    /// The module that declares the target.
    pub module: String,
}

impl TargetRef {
    /// Creates a resolved target reference from its kind, declaration
    /// identity, and declaring module.
    pub fn new(
        kind: TargetKind,
        qualified_name: impl Into<String>,
        module: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            qualified_name: qualified_name.into(),
            module: module.into(),
        }
    }
}

/// A resolved actor-capability reference: the identity behind one
/// [`ServiceOperation::capabilities`](crate::ddd::ServiceOperation::capabilities)
/// name (DD1, pherolang#298).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityRef {
    /// The capability name, as the resolution universe spells it.
    pub name: String,
    /// The name of the actor block that declares the capability, when an
    /// `.actor` artifact was supplied at compile time (the first declaring
    /// block when several do).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_in: Option<String>,
}

impl CapabilityRef {
    /// Creates a capability reference with no known declaring policy.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            declared_in: None,
        }
    }

    /// Chainable setter for the declaring actor block.
    pub fn with_declared_in(mut self, declared_in: Option<String>) -> Self {
        self.declared_in = declared_in;
        self
    }
}

/// A resolved event reference: the identity behind one
/// [`ServiceOperation::emits`](crate::ddd::ServiceOperation::emits) name
/// (DD1, pherolang#298).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRef {
    /// The event name, as the resolution universe spells it.
    pub name: String,
    /// The identity of the `.evt` contract that declares the event, when
    /// the contract was supplied at compile time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// The arm that owns the fact (epic pherolang#381, EV2): `emits
    /// <Event> on <Trigger>` scopes the emission to the operation's bound
    /// transition, spelled exactly as authored. `None` means the event fires
    /// on every committed save of the operation. Additive; omitted when
    /// unscoped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<crate::ddd::TransitionRef>,
    /// The resolved payload bindings, one per event field (epic
    /// pherolang#381): every field the producer serializes, with the
    /// expression that fills it. When [`Self::contract`] is present the list
    /// is complete (explicit bindings plus the implicit same-name ones, in
    /// the event's field order); when it is absent the design was compiled
    /// without its `.evt` contract and the list carries the explicit
    /// bindings only. Additive; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub payload: Vec<PayloadBinding>,
}

impl EventRef {
    /// Creates an event reference with no known declaring contract.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            contract: None,
            arm: None,
            payload: Vec::new(),
        }
    }

    /// Chainable setter for the declaring contract's identity.
    pub fn with_contract(mut self, contract: Option<String>) -> Self {
        self.contract = contract;
        self
    }

    /// Chainable setter for the owning arm (epic pherolang#381, EV2).
    pub fn with_arm(mut self, arm: Option<crate::ddd::TransitionRef>) -> Self {
        self.arm = arm;
        self
    }

    /// Chainable setter for the resolved payload bindings (epic
    /// pherolang#381).
    pub fn with_payload(mut self, payload: Vec<PayloadBinding>) -> Self {
        self.payload = payload;
        self
    }
}

/// One payload binding of an [`EventRef`]: the event field and the
/// phero-expr text that fills it, typed by the driver in the operation's
/// scope (its parameters and, for a repository delegation, the own record
/// bound as `self`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayloadBinding {
    /// The event field name, as the `.evt` contract declares it.
    pub field: String,
    /// The binding expression: the authored text for an explicit binding;
    /// the parameter name or `self.<feature>` for an implicit one.
    pub expr: String,
    /// Whether the source wrote the binding or the compiler completed it.
    pub source: BindingSource,
}

impl PayloadBinding {
    /// Creates a payload binding.
    pub fn new(field: impl Into<String>, expr: impl Into<String>, source: BindingSource) -> Self {
        Self {
            field: field.into(),
            expr: expr.into(),
            source,
        }
    }
}

/// The provenance of a [`PayloadBinding`].
///
/// Serializes as the bare lowercase string `"explicit"` / `"implicit"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BindingSource {
    /// Written in the emission's payload block.
    Explicit,
    /// Completed by the compiler from a same-name operation parameter or a
    /// stored feature of the own record.
    Implicit,
}

/// A resolved decision reference: the identity behind one
/// [`ServiceOperation::invokes`](crate::ddd::ServiceOperation::invokes) /
/// [`Service::decision_dependencies`](crate::ddd::Service::decision_dependencies)
/// name (DD1, pherolang#298).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionRef {
    /// The decision service's name, as the resolution universe spells it
    /// (the same last-segment spelling the name lists lower).
    pub service: String,
    /// The identity of the `.dmn` artifact that declares the service, when
    /// the decision model was supplied at compile time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// The resolved version of the invoked service, when the reference
    /// joined a supplied decision model carrying one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The per-call input/output mappings of an `invokes` entry
    /// (pherolang#512), in source order: an `output` writes the service
    /// output `name` to the class feature `feature`; an `input` reads the
    /// service input `name` from `feature`. A name not listed binds by
    /// name. Sparse: omitted when the entry maps nothing (and always on an
    /// `inject decision` reference).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mappings: Vec<DecisionMapping>,
    /// The `refuse when (<expr>)` condition of an `invokes` entry
    /// (pherolang#512), verbatim phero-expr text: evaluated over the decided
    /// outputs (by their service spelling) together with the operation's
    /// record, before the save. True refuses the operation — nothing is
    /// written. Sparse: omitted when the entry declares no refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refuse_when: Option<String>,
    /// The `effective <field>` per-record model selection of an `invokes`
    /// entry (pherolang#512). When present, `contract`/`version` name the
    /// latest-effective candidate. Sparse: omitted when the entry selects
    /// no version by date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective: Option<EffectiveSelection>,
}

/// One mapping of a [`DecisionRef::mappings`] list (pherolang#512).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionMapping {
    /// Whether `name` is a service input or a service output.
    pub direction: MappingDirection,
    /// The decision service's input or output name.
    pub name: String,
    /// The feature of the operation's class the name maps to.
    pub feature: String,
}

impl DecisionMapping {
    /// Creates a mapping.
    pub fn new(
        direction: MappingDirection,
        name: impl Into<String>,
        feature: impl Into<String>,
    ) -> Self {
        Self {
            direction,
            name: name.into(),
            feature: feature.into(),
        }
    }
}

/// The direction of a [`DecisionMapping`].
///
/// Serializes as the bare lowercase string `"input"` / `"output"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MappingDirection {
    /// `<input> <- <feature>`: the service input is read from the feature.
    Input,
    /// `<output> as <feature>`: the service output is written to the
    /// feature.
    Output,
}

/// The per-record model selection of an `invokes ... effective <field>`
/// entry (pherolang#512): evaluate with the candidate whose `effective` date
/// is the latest one on or before the record's `field` value. A record
/// dated before every candidate has no applicable model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveSelection {
    /// The selector: a `date` feature of the operation's class.
    pub field: String,
    /// The provided model versions declaring the service, ascending by
    /// `effective` date (distinct by construction). Empty when no decision
    /// model was supplied at compile time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<EffectiveCandidate>,
}

/// One candidate of an [`EffectiveSelection`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveCandidate {
    /// The candidate model's `effective` date, ISO-8601 `YYYY-MM-DD`.
    pub effective: String,
    /// The identity of the `.dmn` artifact the candidate was supplied as.
    pub contract: String,
    /// The candidate model's declared `version`, when it declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl DecisionRef {
    /// Creates a decision reference with no known declaring contract or
    /// resolved version.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            contract: None,
            version: None,
            mappings: Vec::new(),
            refuse_when: None,
            effective: None,
        }
    }

    /// Chainable setter for the declaring artifact's identity.
    pub fn with_contract(mut self, contract: Option<String>) -> Self {
        self.contract = contract;
        self
    }

    /// Chainable setter for the resolved version.
    pub fn with_version(mut self, version: Option<String>) -> Self {
        self.version = version;
        self
    }
}
