//! The case-management artifact: cases with their roles, typed case files,
//! plan items (tasks, service tasks, milestones, stages), and entry/exit
//! criteria, produced by the `.cmmn` surface and ingested by downstream
//! consumers exactly like [`crate::ddd::DddModel`],
//! [`crate::events::EventModel`], and [`crate::usecases::UseCaseModel`].
//!
//! The concepts follow OMG CMMN 1.1 (formal/2016-06-01) — case, case file
//! item, stage, task, milestone, sentry — expressed in the pherolang artifact
//! idiom. This is a **definition** artifact: it describes available work and
//! its activation criteria, never running instances.
//!
//! This is a standalone, versioned wire artifact in the [pherolang] family,
//! versioned independently of [`crate::FORMAT_VERSION`] via
//! [`CMMN_MODEL_FORMAT_VERSION`] — the [`crate::ActorModel`] precedent
//! (wire contract rule 10). The [wire format contract](crate#wire-format-contract)
//! applies unchanged, under the ActorModel (not the IFML) empty-model
//! discipline:
//!
//! - **Casing.** Struct fields serialize as `camelCase` (`formatVersion`,
//!   `planItems`, `onParts`); enum variant names serialize as camelCase tags
//!   (`"caseFile"`, `"manualActivation"`).
//! - **Tagged enums.** [`PlanItemKind`] and [`OnPart`] are *adjacently*
//!   tagged like [`crate::TypeRef`] and the use-case artifact's enums:
//!   `{"type": "<variant>", "value": <payload>}`. Unit variants carry no
//!   `"value"` key (`{"type": "milestone"}`). [`PlanItemTransition`],
//!   [`CaseFileTransition`], and [`PlanningMode`] serialize as bare
//!   camelCase strings.
//! - **Version gate.** [`CmmnModel::from_json`] rejects any other
//!   `formatVersion` (absent reports as 0) with
//!   [`crate::IrError::UnsupportedFormatVersion`] rather than guessing.
//! - **Empty = minimal.** Every collection field is `#[serde(default)]` and
//!   omitted when empty (`skip_serializing_if`), and optional fields are
//!   omitted when absent — an empty artifact serializes as exactly
//!   `{"formatVersion":2}`, byte-identical no matter what is added later.
//! - **Forward compatibility.** Unknown JSON fields are ignored on
//!   deserialize; every field added after v1 must follow the same
//!   default + skip discipline.
//! - **Shared IR types.** A case-file item's type reuses the domain IR's
//!   [`crate::TypeRef`] and [`crate::Multiplicity`] (adjacent tagging:
//!   `{"type": "class", "value": {...}}`; `{"lower": 1, "upper": ...}`) —
//!   there is no parallel wire-level type shape. Multiplicity is the
//!   CMMN case-file-item multiplicity: `1..1` (One), `0..1` (ZeroOrOne),
//!   `0..*` (ZeroOrMore). It is always serialized — the artifact-level
//!   default ([`Multiplicity::OPTIONAL`]) is *not* the surface default for
//!   an unannotated item (`1..1`), so the driver writes it explicitly.
//! - **Expressions are verbatim text.** A [`Criterion::when`] if-part
//!   carries the condition's source text exactly as written (wire contract
//!   rule 9) — parsing, typing, and translation are driver/backend concerns,
//!   never a wire concern.
//! - **Plan items are a flat graph.** Stages reference their children by
//!   name ([`StageBody::children`]); there is no nesting inside
//!   [`PlanItem`]. Consumers reconstruct the containment tree; the root
//!   plan items of a case are the ones no stage lists.
//! - **Criteria embed their sentry.** v1 criteria carry their on-parts and
//!   `when` if-part inline; shared/named sentries are a future additive
//!   extension. Lowering criteria to engine sentries is a backend concern.
//! - **Equality policy.** Like every artifact root, [`CmmnModel`] derives
//!   [`Eq`] (wire contract rule 14); this artifact carries no
//!   floating-point values.
//!
//! # Semantics consumers can rely on
//!
//! - [`OnPart::Item`] watches a **standard event** of a plan item
//!   ([`PlanItemTransition`]); [`OnPart::CaseFile`] watches a **transition**
//!   of a case-file item ([`CaseFileTransition`]); [`OnPart::Event`] names a
//!   domain event from an imported `.evt` contract (resolution is a driver
//!   concern).
//! - A [`Criterion`] is satisfied when **all** of its on-parts have
//!   occurred (since the criterion's owner became available) and its `when`
//!   if-part, if present, holds at that moment.
//! - [`CaseDef::start`] (pherolang#463) names the aggregate event that
//!   starts a case instance. The engine has nowhere to put it, so it is
//!   host metadata: the host starts a case instance when the event lands
//!   and seeds the case file with the aggregate.
//! - [`Role::actor`] is pherolang-side metadata binding a case role to an
//!   `.actor` surface actor; it is validated by the driver and carries no
//!   CMMN semantics.
//! - [`ServiceDef::execute`] names a `.ddd` service operation as
//!   `alias.Service.operation`, resolved by the driver (the use-case
//!   `realizes` rule).
//! - [`PlanItem::decision_task`] carries a decision task's `.dmn` binding:
//!   [`DecisionTaskBinding::invokes`] names a `.dmn` decision service
//!   **as written** (resolution by the last segment, the rule-17
//!   convention — a driver concern), and its `inputs`/`outputs` name
//!   case-file items of the same case. The binding may carry a **version
//!   pin** (pherolang#154): [`DecisionTaskBinding::pin`] reuses the shared
//!   [`crate::dmn::VersionPin`] shape, resolved by the driver against the
//!   models' `version` metadata. Every other plan item omits the field
//!   (the empty = minimal rule).
//!
//! # Resolved companions (CM1, pherolang#425)
//!
//! Every reference a consumer acts on carries a **resolved companion**
//! beside its authored spelling (the DD1 discipline of the design
//! artifact): [`ServiceDef::execute_ref`] (the executed operation),
//! [`DecisionTaskBinding::invokes_ref`] (the invoked decision service,
//! contract and resolved version), [`Role::actor_ref`] (the bound actor and
//! its declaring block), and [`CaseFileItem::design`] (the design that
//! shapes the item's class, when one does). Each is sparse — omitted when
//! the reference did not join a supplied artifact — so an artifact compiled
//! without its imports serializes exactly as before. The same case shape
//! travels inside a `.ddd` design artifact as
//! [`crate::ddd::OwnedCase`] (ADR 0014).
//!
//! [pherolang]: https://github.com/yestechgroup/pherolang

use serde::{Deserialize, Serialize};

use crate::{Multiplicity, TypeRef};

/// The artifact format version this crate writes and accepts for
/// case-management artifacts ([`CmmnModel`]).
///
/// Bump whenever the case wire format changes incompatibly; this marker is
/// versioned independently of every other artifact marker — see the
/// [version-marker inventory](crate#version-markers).
pub const CMMN_MODEL_FORMAT_VERSION: u32 = 2;

/// The root of a case-management artifact: the declared cases, each with
/// its roles, case file, and plan, in declaration order.
///
/// See the [wire format contract](crate#wire-format-contract) and the
/// [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CmmnModel {
    /// Artifact format version. Always [`CMMN_MODEL_FORMAT_VERSION`] for
    /// artifacts this crate writes; [`CmmnModel::from_json`] rejects
    /// anything else.
    pub format_version: u32,
    /// Declared cases, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<CaseDef>,
}

impl CmmnModel {
    /// Creates an empty case artifact with [`CMMN_MODEL_FORMAT_VERSION`]
    /// stamped.
    pub fn new() -> Self {
        Self {
            format_version: CMMN_MODEL_FORMAT_VERSION,
            cases: Vec::new(),
        }
    }
}

crate::wire::versioned_artifact!(CmmnModel, CMMN_MODEL_FORMAT_VERSION, "the case artifact");

/// A declared case: roles, the typed case file, and the flat plan-item
/// graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseDef {
    /// Case name, unique within its artifact (uniqueness is a driver
    /// concern, not a wire concern).
    pub name: String,
    /// Human-readable description from the declaration's doc comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The `version "X.Y.Z"` metadata (CM7, pherolang#431), as written: the
    /// compatibility contract a consumer pins running instances against.
    /// Additive; omitted for an unversioned case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The case's start trigger (pherolang#463): the aggregate event that
    /// starts a case instance. The engine `CaseDefinition` has no slot for
    /// it, so it travels here as host metadata — a host starts the case
    /// when the event lands. Additive; omitted when the case declares none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<CaseStart>,
    /// The capability starting the case requires (CM3, pherolang#427), as
    /// written. Additive; omitted when the case declares none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    /// The resolved companion of [`CaseDef::requires`] (CM3): the capability
    /// and its declaring actor block — what a consumer's Cedar enforcement
    /// keys on. Omitted when no `.actor` artifact declared it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_ref: Option<crate::ddd::CapabilityRef>,
    /// The events the case's **outcome** publishes when it completes (CM4,
    /// pherolang#428), resolved against the imported `.evt` contracts.
    /// Additive; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emits: Vec<crate::ddd::EventRef>,
    /// The producer contract of the case's emissions (CM4, EV3): present —
    /// always the transactional outbox — exactly when the case or one of its
    /// milestones emits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission: Option<crate::ddd::EmissionContract>,
    /// The case's declared **subscriptions** (CM4): every bare `.evt`
    /// on-part, lowered as an event the case consumes, with the plan items
    /// whose criteria watch it — what the consumer wires to a channel.
    /// Additive; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscriptions: Vec<CaseSubscription>,
    /// The case roles, in declaration order. Human tasks name one as their
    /// performer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<Role>,
    /// The case-file items, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub case_file: Vec<CaseFileItem>,
    /// The plan items, in declaration order, as a **flat** graph: stages
    /// reference their children by name. A case's root plan items are the
    /// ones no stage lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_items: Vec<PlanItem>,
}

/// A case role: a named case participant human tasks can perform. An
/// optional `.actor` binding is pherolang-side authorization metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    /// Role name, unique within its case (a driver concern).
    pub name: String,
    /// The bound `.actor` surface actor, when the case binds one. Validated
    /// by the driver; carries no CMMN semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// The resolved companion of [`Role::actor`] (CM1): the actor and the
    /// actor block that declares it, when an `.actor` artifact declaring
    /// it was supplied. Additive; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_ref: Option<ActorRef>,
}

/// A resolved actor reference: the identity behind one [`Role::actor`]
/// name (CM1, pherolang#425).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActorRef {
    /// The actor name, as the declaring block spells it.
    pub name: String,
    /// The name of the actor block that declares the actor (the first
    /// declaring block when several do).
    pub declared_in: String,
}

impl ActorRef {
    /// Creates a resolved actor reference.
    pub fn new(name: impl Into<String>, declared_in: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            declared_in: declared_in.into(),
        }
    }
}

/// A typed case-file item: a named slot in the case file holding domain
/// data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseFileItem {
    /// Item name, unique within its case (a driver concern).
    pub name: String,
    /// Human-readable description from the declaration's doc comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The item's resolved domain type.
    #[serde(rename = "type")]
    pub ty: TypeRef,
    /// The item's multiplicity: `1..1` (One), `0..1` (ZeroOrOne), or
    /// `0..*` (ZeroOrMore). Always serialized — see the [module
    /// docs](self).
    pub multiplicity: Multiplicity,
    /// The design that shapes the item's class (CM1), when a supplied (or,
    /// for an owned case, the owning) design application designs it.
    /// Additive; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<CaseDesignRef>,
}

/// The resolved design behind a [`CaseFileItem`]'s class (CM1,
/// pherolang#425): which module designs it, as what, and — for an entity —
/// its aggregate boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseDesignRef {
    /// The module declaring the design.
    pub module: String,
    /// The design's stereotype.
    pub stereotype: crate::ddd::Stereotype,
    /// The design's effective aggregate boundary, when the design artifact
    /// decides it (`Design::is_aggregate_root`). Absent is unknown, never
    /// false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate_root: Option<bool>,
    /// Whether the item holds the aggregate **by identity** (CM2,
    /// pherolang#426): `true` for an aggregate-root entity — the case file
    /// refers to the live aggregate instance, not a copy. Value designs (and
    /// non-root members) stay by-value; omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_identity: bool,
}

/// A plan item: one unit of planned work or structure — a human task, a
/// service task, a milestone, or a stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    /// Plan item name, unique within its case (a driver concern).
    pub name: String,
    /// Human-readable description from the declaration's doc comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The structural kind of this plan item.
    pub kind: PlanItemKind,
    /// Entry criteria, in declaration order: each satisfies when all its
    /// on-parts have occurred and its `when` if-part holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entry: Vec<Criterion>,
    /// Exit criteria, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exit: Vec<Criterion>,
    /// Control rules, when any is set explicitly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<ControlRules>,
    /// Planning mode: discretionary work a knowledge worker can plan into
    /// the case.
    #[serde(default, skip_serializing_if = "PlanningMode::is_none")]
    pub planning: PlanningMode,
    /// The decision-task binding, when this item invokes a `.dmn` decision
    /// service (the `decision` plan-item kind). `None` for every other
    /// kind. The invoked service's qualified name is carried **as
    /// written** — resolution is a driver concern, never a wire concern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_task: Option<DecisionTaskBinding>,
    /// The capability claiming/completing this human task or planning this
    /// discretionary item requires (CM3, pherolang#427), as written.
    /// Additive; omitted when the item declares none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    /// The resolved companion of [`PlanItem::requires`] (CM3). Omitted when
    /// no `.actor` artifact declared the capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_ref: Option<crate::ddd::CapabilityRef>,
    /// The events reaching this milestone publishes (CM4, pherolang#428),
    /// resolved against the imported `.evt` contracts. Additive; omitted
    /// when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emits: Vec<crate::ddd::EventRef>,
}

/// A case's start trigger (pherolang#463): `start on <item>.<trigger>;`.
/// The item is a case-file item holding an aggregate root **by identity**;
/// the on-part is its creation ([`OnPart::CaseFile`] with
/// [`CaseFileTransition::Create`]), a machine transition
/// ([`OnPart::Transition`]), or a domain event an operation acting on the
/// aggregate emits ([`OnPart::DomainEvent`]) — the criterion on-part
/// resolution, reused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseStart {
    /// The case-file item whose aggregate starts the case.
    pub item: String,
    /// The resolved event that starts it.
    pub on: OnPart,
}

/// One subscription of a case (CM4, pherolang#428): an `.evt` event the
/// case consumes, with the plan items whose criteria watch it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseSubscription {
    /// The consumed event and its declaring contract (the `.evt` import as
    /// written).
    pub event: crate::ddd::EventRef,
    /// The plan items whose entry or exit criteria watch the event, in
    /// declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

/// The structural kind of a [`PlanItem`].
///
/// Adjacently tagged: `{"type": "task", "value": {...}}`,
/// `{"type": "service", "value": {...}}`, `{"type": "milestone"}`,
/// `{"type": "stage", "value": {...}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum PlanItemKind {
    /// A human task performed by a case role.
    Task(TaskDef),
    /// A service task invoking a `.ddd` service operation.
    Service(ServiceDef),
    /// A milestone: a goal in the case plan, reached when its entry
    /// criteria satisfy. Milestones carry no exit criteria.
    Milestone,
    /// A timer event listener (pherolang#464): occurs once its duration
    /// elapses while it is available (`{"type": "timer", "value": {...}}`).
    /// A timer carries no criteria or control rules (CMMN 1.1 Table
    /// 5.24/5.55); downstream items react to its `occur`.
    Timer(TimerDef),
    /// A stage grouping child plan items.
    Stage(StageBody),
}

/// A timer event listener's definition (pherolang#464).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerDef {
    /// The ISO-8601 duration as written (`PT72H`), validated by the driver.
    pub duration: String,
    /// How many times the timer fires (`repeat <n>;`, the ISO-8601
    /// `R<n>/` repetition), when declared. Omitted for a one-shot timer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
}

/// A human [`PlanItemKind::Task`]: work performed by a case role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDef {
    /// The performing role's name, when declared. Resolved against the
    /// case's roles by the driver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer: Option<String>,
}

/// A service [`PlanItemKind::Service`]: automated work invoking a `.ddd`
/// service operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDef {
    /// The invoked operation as `alias.Service.operation`, resolved by the
    /// driver (the use-case `realizes` rule).
    pub execute: String,
    /// The resolved companion of [`ServiceDef::execute`] (CM1): the
    /// operation's identity inside its design application. Additive;
    /// omitted when the binding did not resolve against a supplied design.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execute_ref: Option<OperationRef>,
    /// The resolved parameter bindings of the executed operation
    /// (pherolang#467): one entry per operation parameter, in parameter
    /// order, naming the case-file item (and feature path) that supplies it
    /// — what a host hands the operation when the task runs. Sparse: omitted
    /// when the operation did not resolve or could not be bound completely.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ParameterSource>,
}

/// A resolved service-operation reference: the identity behind one
/// [`ServiceDef::execute`] binding (CM1, pherolang#425).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationRef {
    /// The service's declaration identity — `<Application>.<module>.<Service>`,
    /// the same spelling as [`crate::ddd::TargetRef::qualified_name`].
    pub service: String,
    /// The module that declares the service.
    pub module: String,
    /// The operation name.
    pub operation: String,
}

impl OperationRef {
    /// Creates a resolved operation reference.
    pub fn new(
        service: impl Into<String>,
        module: impl Into<String>,
        operation: impl Into<String>,
    ) -> Self {
        Self {
            service: service.into(),
            module: module.into(),
            operation: operation.into(),
        }
    }
}

/// A decision task's binding: the invoked `.dmn` decision service plus the
/// case-file items feeding it and receiving its outputs. The plan item's
/// `decision` kind carries it; every other kind leaves it `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionTaskBinding {
    /// The invoked decision service's qualified name, **as written** (the
    /// rule-17 convention: the driver resolves it by its last segment;
    /// the wire keeps the authored spelling — the key a decision-task
    /// executor registry resolves).
    pub invokes: String,
    /// The **version pin** the clause wrote (pherolang#154), when any — the
    /// shared [`crate::dmn::VersionPin`] shape. Resolution against the
    /// models' `version` metadata is a driver concern; the wire carries
    /// the pin as declared. Omitted for the pin-less clause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<crate::dmn::VersionPin>,
    /// The case-file items feeding the decision, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// The case-file items receiving the decision's outputs, in
    /// declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    /// The resolved companion of [`DecisionTaskBinding::invokes`] (CM1):
    /// the decision service, its declaring `.dmn` artifact (named by the
    /// case file's `.dmn` import **as written** — a host-independent
    /// identity), and the version the pin resolved to — the shared
    /// [`crate::ddd::DecisionRef`] shape. Additive; omitted when the
    /// binding did not join a supplied decision model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invokes_ref: Option<crate::ddd::DecisionRef>,
    /// Where each service input comes from (pherolang#467): one entry per
    /// supplied service input, in service order — the case-file item and,
    /// when a feature of a class-typed item supplies it, the feature path.
    /// Sparse: omitted when the service did not resolve.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_sources: Vec<ParameterSource>,
    /// Where each service output lands (pherolang#467): one entry per bound
    /// output item, naming the decision whose result it receives as the
    /// `parameter`. Sparse: omitted when the service did not resolve.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_targets: Vec<ParameterSource>,
}

/// One resolved parameter mapping (pherolang#467): a named parameter of an
/// invoked operation or decision service, and the case-file item — with an
/// optional feature path into it — on the case's side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParameterSource {
    /// The parameter on the invoked side (an operation parameter, a decision
    /// service input, or — for an output — the decision).
    pub parameter: String,
    /// The case-file item on the case's side.
    pub item: String,
    /// The dotted feature path inside the item, when a feature rather than
    /// the whole item supplies the value (`ticketNo`, `owner.email`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// A [`PlanItemKind::Stage`]: a grouping of child plan items, referenced by
/// name in the flat plan graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageBody {
    /// Child plan item names, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<String>,
}

/// An entry or exit criterion: the inline sentry of a [`PlanItem`].
///
/// v1 embeds the sentry's parts; named/shared sentries are a future
/// additive extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Criterion {
    /// The on-parts, in declaration order. All must have occurred for the
    /// criterion to satisfy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_parts: Vec<OnPart>,
    /// The `when` if-part: a boolean condition over the case file and plan
    /// items, as **verbatim source text** (wire contract rule 9). Optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
}

impl CaseDef {
    /// The machine transition `criterion` watches when the transition is
    /// **observable through the case file** (pherolang#452): the criterion's
    /// only on-part is a [`OnPart::Transition`] whose
    /// [`sole_entry`](OnPart::Transition::sole_entry) holds, over a
    /// single-valued case-file item of this case. Then "the item was updated
    /// and its `machine` field is `to`" is exactly "the trigger fired", and a
    /// lowering may watch the case-file `update` with that state test as an
    /// if-part. Returns the item, the machine's state field, and `to`.
    pub fn state_observed_transition<'a>(
        &'a self,
        criterion: &'a Criterion,
    ) -> Option<(&'a CaseFileItem, &'a str, &'a str)> {
        let [OnPart::Transition {
            item,
            machine,
            to,
            sole_entry: true,
            ..
        }] = criterion.on_parts.as_slice()
        else {
            return None;
        };
        self.case_file
            .iter()
            .find(|candidate| &candidate.name == item && !candidate.multiplicity.is_many())
            .map(|candidate| (candidate, machine.as_str(), to.as_str()))
    }
}

/// One on-part of a [`Criterion`]: what the criterion reacts to.
///
/// Adjacently tagged: `{"type": "item", "value": {...}}`,
/// `{"type": "caseFile", "value": {...}}`,
/// `{"type": "event", "value": "<name>"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum OnPart {
    /// A standard event of a plan item, by name.
    Item {
        /// The watched plan item's name.
        item: String,
        /// The watched standard event.
        event: PlanItemTransition,
    },
    /// A transition of a case-file item, by name.
    CaseFile {
        /// The watched case-file item's name.
        item: String,
        /// The watched transition.
        transition: CaseFileTransition,
    },
    /// A domain event from an imported `.evt` contract, by name.
    Event(String),
    /// A **machine transition** of the aggregate a case-file item references
    /// (CM2, pherolang#426): `on ticket.approve` where the item's design
    /// declares a machine transition triggered by `approve`. Additive
    /// variant.
    Transition {
        /// The watched case-file item's name.
        item: String,
        /// The transition trigger, as the machine declares it.
        trigger: String,
        /// The machine's state field on the item's class.
        machine: String,
        /// The transition's source states, sorted.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        from: Vec<String>,
        /// The transition's target state.
        to: String,
        /// `true` when observing the state field become [`to`](Self) is
        /// observing this trigger (pherolang#452): every transition the
        /// trigger fires enters `to`, every transition into `to` carries the
        /// trigger, none of them is a self-loop, and `to` is not the
        /// machine's initial state. A case-file `update` whose state is `to`
        /// is then this transition — the reference case lowering relies on
        /// it. Additive; omitted when `false`.
        #[serde(
            rename = "soleEntry",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        sole_entry: bool,
    },
    /// A **domain event an operation emits** on the aggregate a case-file
    /// item references (CM2): `on ticket.RefundRequested`, resolved through
    /// the design's `emittedRefs` — the event plus its contract and owning
    /// arm. Additive variant.
    DomainEvent {
        /// The watched case-file item's name.
        item: String,
        /// The resolved emitted event (the design's companion shape).
        event: crate::ddd::EventRef,
        /// Every operation acting on the item's aggregate that emits the
        /// event, in declaration order: `<Service>.<operation>`, or
        /// `<Design>.<operation>` for a child-scoped operation of the root
        /// (pherolang#453). Never empty.
        operations: Vec<String>,
    },
}

/// The plan-item standard event an [`OnPart::Item`] watches.
///
/// Serializes as a bare camelCase string: `"occur"`, `"complete"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanItemTransition {
    /// The item was created.
    Create,
    /// The item became available.
    Enable,
    /// The item started.
    Start,
    /// The item completed.
    Complete,
    /// The item was terminated.
    Terminate,
    /// The item faulted.
    Fail,
    /// A milestone occurred / a listener fired.
    Occur,
}

impl PlanItemTransition {
    /// The wire (and source) spelling: `"complete"`, `"occur"`.
    pub fn as_str(self) -> &'static str {
        match self {
            PlanItemTransition::Create => "create",
            PlanItemTransition::Enable => "enable",
            PlanItemTransition::Start => "start",
            PlanItemTransition::Complete => "complete",
            PlanItemTransition::Terminate => "terminate",
            PlanItemTransition::Fail => "fail",
            PlanItemTransition::Occur => "occur",
        }
    }
}

/// The case-file transition an [`OnPart::CaseFile`] watches.
///
/// Serializes as a bare camelCase string: `"create"`, `"update"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaseFileTransition {
    /// The item was created.
    Create,
    /// The item was updated.
    Update,
    /// The item was deleted.
    Delete,
    /// A child case-file item was added.
    AddChild,
    /// A child case-file item was removed.
    RemoveChild,
}

impl CaseFileTransition {
    /// The wire (and source) spelling: `"create"`, `"addChild"`.
    pub fn as_str(self) -> &'static str {
        match self {
            CaseFileTransition::Create => "create",
            CaseFileTransition::Update => "update",
            CaseFileTransition::Delete => "delete",
            CaseFileTransition::AddChild => "addChild",
            CaseFileTransition::RemoveChild => "removeChild",
        }
    }
}

/// The planning mode of a [`PlanItem`]: how the item relates to runtime
/// planning.
///
/// Serializes as a bare camelCase string: `"none"`, `"manual"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanningMode {
    /// Default: the item is part of the declared plan.
    #[default]
    None,
    /// Discretionary: a knowledge worker plans the item into the case.
    Manual,
}

impl PlanningMode {
    /// True for the default ([`PlanningMode::None`]); the wire omits the
    /// field entirely for it.
    pub fn is_none(&self) -> bool {
        matches!(self, PlanningMode::None)
    }
}

/// The control rules of a [`PlanItem`], when any is set explicitly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlRules {
    /// The item is required: its containing stage cannot complete without
    /// it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// Explicit manual-activation override. `None` keeps the default
    /// (manual activation: entry criteria enable the item, a human starts
    /// it); `Some(false)` is auto-start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_activation: Option<bool>,
    /// The item repeats on completion.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repetition: bool,
}
