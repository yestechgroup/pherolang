//! The `.cmmn` → [cmmn-rs](https://github.com/yestechgroup/cmmn-rs) backend:
//! lowers a compiled [`CmmnModel`] artifact into the JSON `CaseDefinition`
//! the cmmn-rs engine (`cmmn-json` → `cmmn-core`) consumes — pherolang
//! authors and validates the case, cmmn-rs executes it.
//!
//! This backend consumes **only** the [`phero_ir::cmmn::CmmnModel`] artifact
//! plus the domain [`phero_ir::Model`] its case-file types resolve against
//! (the [`phero_backend_cedar`](https://docs.rs/phero-backend-cedar) pair
//! precedent: the artifact is the contract, the domain model supplies the
//! class features the case file's items carry as engine-visible
//! properties).
//!
//! # The seam
//!
//! * A case lowers to one engine `CaseDefinition` (pretty JSON): the case
//!   file items become `caseFileModel` entries (properties = the features
//!   of the domain class the item is typed by, attributes only), the plan
//!   lowers to the engine's flat `planModel` graph with a synthetic root
//!   stage (`<case>_plan`, auto-complete), roles lower keyed by name, and
//!   each criterion becomes its own engine sentry (`sentry_<item>_<n>`)
//!   referenced by a generated criterion (`crit_<item>_<n>`).
//! * A human task lowers to `taskType: "User"` with `requiredRole`; a
//!   service task lowers to `taskType: "Process"` whose `processRef` is
//!   the resolved `alias.Service.operation` — the key the engine's task
//!   executor registry resolves (the engine executes composition tasks
//!   through a registered `TaskExecutor` seam at activation). A decision
//!   task (a plan item carrying a
//!   [`DecisionTaskBinding`](phero_ir::cmmn::DecisionTaskBinding)) lowers
//!   exactly like a service task: `taskType: "Process"` whose `processRef`
//!   is the **authored** `invokes` qualified name — the key a
//!   decision-task executor registry resolves.
//! * Parameter mappings (pherolang#467): a service task's resolved
//!   `parameters` lower to engine `Input` mappings, a decision task's
//!   `inputSources` to `Input` and its `outputTargets` to `Output` mappings
//!   (both compositions are blocking, so outputs are allowed). A mapping
//!   whose source is a feature of the item carries the FEEL transformation
//!   `value.<path>`. The engine then hands the executor the mapped values
//!   (`TaskRequest.inputs`) and writes a decision's outputs back into the
//!   case file. Decision tasks keep the `Process` composition (the
//!   executor-registry key consumers already register); the engine's
//!   `Decision` composition is a follow-up.
//! * A discretionary task is **excluded from its stage's children** (the
//!   engine instantiates only the containment tree at case start) and
//!   becomes a `discretionaryItem` plus a `planningTable` attached to the
//!   stage it was declared in (or the root stage for top-level items).
//! * A timer (pherolang#464) lowers to the engine's timer event listener,
//!   `{"EventListener": {"Timer": {"duration_iso": "<duration>"}}}`, with no
//!   criteria or control (the engine validates both away). `repeat <n>;` is
//!   the named [`GenerateError::TimerRepetition`] rejection (the engine
//!   defers ISO-8601 repetition), as is a year/month duration
//!   ([`GenerateError::TimerCalendarUnit`]). The host fires an armed timer
//!   with `CaseAction::TimerFired` once `CaseEngine::due_timers` lists it.
//! * `required;` lowers to `requiredRule {condition: null}`, `repeats;` to
//!   `repetitionRule {condition: null}`, and `auto;` to
//!   `manualActivationRule {condition: Feel("false")}` — an explicit FALSE
//!   rule is auto-start (the engine's absent-rule default is manual
//!   activation, per CMMN 1.1 Table 5.51).
//!
//! # Expressions: phero-expr authored, FEEL executed
//!
//! The engine evaluates sentry if-parts as FEEL against the case file
//! scope. A `when` condition is therefore **translated** from phero-expr to
//! FEEL at generate time, within a documented subset:
//!
//! | phero-expr | FEEL |
//! |---|---|
//! | `a && b`, `a \|\| b`, `!a` | `a and b`, `a or b`, `not (a)` |
//! | `=`, `!=`, `<`, `<=`, `>`, `>=` | identical (`==` becomes `=`) |
//! | `x == null`, `x != null` on a case-file item | `x = {}`, `x != {}` (the engine surfaces an uncreated item as an empty context) |
//! | `+`, `-`, `*`, `/` | identical (R1/R4 already enforced at compile) |
//! | `x.size()` | `count(x)` (spec A5) |
//! | `x.sum()` | `sum(x)` (spec A6) |
//! | `case_file.x`, bare `x` | `x` (the engine's scope keys are the case-file items) |
//! | `a.b.c` navigation | `a.b.c` |
//! | `a?.b` safe navigation | `a.b` (FEEL paths propagate `null`; an uncreated item's keys read as `null`) |
//! | `a ?: b` coalescing | `(if a = null then b else a)` |
//! | `EnumName.Member` (a domain enum literal) | `"Member"` (the engine scope holds the literal name, the wire form) |
//! | literals, `date("...")` | identical |
//! | `if c { t } else { e }` | `if c then t else e` |
//!
//! Safe navigation and coalescing are what make a feature of an optional
//! (`[0..1]`) case-file item testable — the item attached after the case
//! starts (pherolang#504).
//!
//! Everything else — `let`, lambdas,
//! list literals, model operations, and the remaining collection algebra —
//! is a **named generate-time error** ([`GenerateError`]), the
//! Cedar-backend convention: the backend rejects what it cannot map,
//! naming the case and plan item.
//!
//! One more rejection documents an engine gap honestly: a **plan-item
//! predicate inside a `when`** (the engine evaluates if-parts against the
//! case-file scope alone; plan-item states are on-parts, not scope lookups).
//!
//! # Start triggers are host metadata
//!
//! A case's `start on <item>.<trigger>;` ([`CaseDef::start`], pherolang#463)
//! has no slot in the engine `CaseDefinition` — the engine starts a case
//! only when its host calls `CaseEngine::start`. The backend therefore
//! leaves it out of the emitted JSON; the artifact carries it, and the host
//! starts an instance when the named aggregate event lands
//! (`docs/CMMN.md#starting-a-case`).
//!
//! # Machine transitions through the case file
//!
//! A criterion whose only on-part is a machine transition the artifact
//! marks `soleEntry`, over a single-valued case-file item
//! ([`CaseDef::state_observed_transition`](phero_ir::cmmn::CaseDef::state_observed_transition)),
//! lowers to a case-file `Update` on-part plus the if-part
//! `<item>.<machine> = "<to>"` (and-ed before any `when`): the trigger is
//! the only way into `to`, so the state becoming `to` is the transition
//! (pherolang#452). The host reflects each save of the by-identity
//! aggregate as a case-file update. Any other transition lowers through an
//! external listener (below).
//!
//! # External triggers are host-raised listeners
//!
//! The engine's `OnPart` watches plan-item and case-file transitions only,
//! and its one host-raised input is a `User` event listener
//! (`CaseAction::UserEvent`). Every on-part whose trigger lives outside the
//! case — a **bare `.evt` event**, a **machine transition** the case file
//! cannot observe, and a **domain event** an operation emits on the
//! referenced aggregate (pherolang#452) — therefore lowers to a generated
//! `User` listener on the case plan model, watched with a plan-item `Occur`
//! on-part. One listener stands for one trigger per case and is shared by
//! every criterion that watches it; its id is deterministic
//! (`on_event_<Event>`, `on_transition_<item>_<trigger>`,
//! `on_domain_event_<item>_<Event>`, suffixed `_<n>` on a clash with a plan
//! item, a case-file item, or the plan model). [`external_listeners`] is the
//! host's wiring table: when the trigger lands (the `.evt` delivery, the
//! machine transition, the emitting operation's outbox row), the host
//! applies `CaseAction::UserEvent` to that listener's instance. A listener
//! occurs once per case instance, so a repeated trigger is observed the
//! first time only.
//!
//! # Determinism
//!
//! The emitted JSON is byte-stable: key sections serialize in declaration
//! order (typed structs), the engine's keyed sections serialize sorted
//! (`BTreeMap`), and sentry/criterion ids derive from plan item names
//! (`sentry_<item>_entry_<n>` / `crit_<item>_entry_<n>`, `exit_<n>`
//! likewise). Regenerating the same artifact always yields the same bytes.

pub mod compat;
use std::collections::BTreeMap;

use serde::Serialize;

use phero_ir::cmmn::{
    CaseDef, CaseFileItem, CaseFileTransition, CmmnModel, Criterion, OnPart, ParameterSource,
    PlanItem, PlanItemKind, PlanItemTransition, PlanningMode,
};
use phero_ir::{Model, PrimitiveType, TypeRef};

/// A generate-time failure: the artifact is valid pherolang but names
/// something the engine cannot express today (the Cedar-backend
/// convention — rejections name the case and plan item).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GenerateError {
    /// A `when` condition references a plan item. The engine evaluates
    /// if-parts against the case-file scope; plan-item states are on-parts.
    #[error("case '{case}': plan item '{item}': the when condition references plan item '{reference}'; only case-file items can appear in a when condition")]
    PlanItemPredicate {
        /// The declaring case.
        case: String,
        /// The declaring plan item.
        item: String,
        /// The referenced plan item.
        reference: String,
    },
    /// A `when` condition uses a construct outside the FEEL-translatable
    /// subset.
    #[error("case '{case}': plan item '{item}': {reason} in the when condition; only case-file navigation, comparisons, boolean logic, arithmetic, size()/sum(), literals, and if/else translate to FEEL")]
    Untranslatable {
        /// The declaring case.
        case: String,
        /// The declaring plan item.
        item: String,
        /// What cannot be translated.
        reason: String,
    },
    /// A milestone carries `auto;` — the manual activation rule is not
    /// applicable to milestones (CMMN 1.1 Table 5.55; the engine validates
    /// it as `ForbiddenRule`).
    #[error("case '{case}': milestone '{item}' cannot carry `auto;`; the manual activation rule is not applicable to milestones")]
    MilestoneAutoActivation {
        /// The declaring case.
        case: String,
        /// The milestone.
        item: String,
    },
    /// A timer declares `repeat <n>;`. The engine's timer listener fires
    /// once; ISO-8601 repetition (`R<n>/`) is deferred in cmmn-rs, so the
    /// reference lowering rejects it rather than dropping it (pherolang#464).
    #[error("case '{case}': timer '{item}' repeats {count} times; the case engine's timer listener fires once (repetition is deferred)")]
    TimerRepetition {
        /// The declaring case.
        case: String,
        /// The timer.
        item: String,
        /// The declared repeat count.
        count: u32,
    },
    /// A timer's duration uses a year (`Y`) or month (`M`) designator,
    /// whose length is calendar-dependent; the engine's timer needs a fixed
    /// duration (pherolang#464).
    #[error("case '{case}': timer '{item}' duration '{duration}' uses a year or month designator; the case engine supports fixed durations (W, D, H, M, S) only")]
    TimerCalendarUnit {
        /// The declaring case.
        case: String,
        /// The timer.
        item: String,
        /// The duration as written.
        duration: String,
    },
    /// A case-file item's multiplicity is outside the engine's vocabulary.
    #[error("case '{case}': case-file item '{item}' has multiplicity [{lower}..{upper}]; the engine supports [0..1], [1..1], [0..*], and [1..*]")]
    UnsupportedMultiplicity {
        /// The declaring case.
        case: String,
        /// The case-file item.
        item: String,
        /// The lower bound.
        lower: u32,
        /// The upper bound (`*` for unbounded).
        upper: String,
    },
}

/// One generated case definition: the case's name and its engine-ready
/// JSON (`cmmn-json::deserialize_case_definition` consumes it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseDefinitionJson {
    /// The case's name.
    pub case: String,
    /// The pretty-printed `CaseDefinition` JSON.
    pub json: String,
}

/// Lowers every case of the artifact into engine-ready `CaseDefinition`
/// JSON, one entry per case, in declaration order.
pub fn generate(
    model: &CmmnModel,
    domains: &Model,
) -> Result<Vec<CaseDefinitionJson>, GenerateError> {
    model
        .cases
        .iter()
        .map(|case| {
            Ok(CaseDefinitionJson {
                case: case.name.clone(),
                json: serde_json::to_string_pretty(
                    &CaseDefinitionEmitter::new(case, domains).emit()?,
                )
                .map_err(|_| GenerateError::Untranslatable {
                    case: case.name.clone(),
                    item: String::new(),
                    reason: "the lowered definition does not serialize".to_string(),
                })?,
            })
        })
        .collect()
}

/// Lowers every case a **design artifact** owns (CM1, ADR 0014) — the cases
/// under each module's `cases`, in module then declaration order — exactly
/// as [`generate`] lowers a standalone case artifact. This is the reference
/// lowering a consumer of the design artifact reuses instead of writing a
/// second one; the engine gate (`tests/engine.rs`) runs its output.
pub fn generate_owned(
    design: &phero_ir::ddd::DddModel,
    domains: &Model,
) -> Result<Vec<CaseDefinitionJson>, GenerateError> {
    let mut model = CmmnModel::new();
    model.cases = design
        .modules
        .iter()
        .flat_map(|module| module.cases.iter().map(|owned| owned.case.clone()))
        .collect();
    generate(&model, domains)
}

/// The external trigger a generated `User` listener stands for
/// (pherolang#452): what the host watches before it raises the listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalTrigger {
    /// A bare `.evt` on-part: the host raises the listener when the event is
    /// delivered to the case (its `subscriptions[]` entry).
    Event {
        /// The `.evt` event name.
        name: String,
    },
    /// A machine transition of the aggregate a case-file item references,
    /// one the case file cannot observe: the host raises the listener when
    /// the trigger fires on that aggregate.
    Transition {
        /// The case-file item holding the aggregate.
        item: String,
        /// The transition trigger.
        trigger: String,
        /// The machine's state field on the item's class.
        machine: String,
        /// The transition's target state.
        to: String,
    },
    /// A domain event an operation emits on the aggregate a case-file item
    /// references: the host raises the listener when one of `operations`
    /// lands the event (its outbox row).
    DomainEvent {
        /// The case-file item holding the aggregate.
        item: String,
        /// The emitted event's name.
        event: String,
        /// The emitting operations, as the artifact lists them.
        operations: Vec<String>,
    },
}

/// One generated host-raised listener: the case, the listener's plan-item
/// id in the emitted `CaseDefinition`, and the trigger it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalListener {
    /// The declaring case.
    pub case: String,
    /// The listener's plan-item id (`CaseAction::UserEvent` targets its
    /// instance).
    pub listener: String,
    /// What the host watches.
    pub trigger: ExternalTrigger,
}

/// The host wiring table of [`generate`]'s output: every external trigger
/// of every case, with the `User` listener the lowering generated for it,
/// in case then first-use order. A host raises
/// `CaseAction::UserEvent(<listener instance>)` when the trigger lands.
pub fn external_listeners(model: &CmmnModel) -> Vec<ExternalListener> {
    model.cases.iter().flat_map(case_listeners).collect()
}

/// [`external_listeners`] for the cases a design artifact owns — the table
/// matching [`generate_owned`].
pub fn external_listeners_owned(design: &phero_ir::ddd::DddModel) -> Vec<ExternalListener> {
    design
        .modules
        .iter()
        .flat_map(|module| {
            module
                .cases
                .iter()
                .flat_map(|owned| case_listeners(&owned.case))
        })
        .collect()
}

/// The trigger an on-part needs a listener for, or `None` when the on-part
/// lowers natively (plan-item, case-file, or a case-file-observed
/// transition).
fn external_trigger(
    case: &CaseDef,
    criterion: &Criterion,
    part: &OnPart,
) -> Option<ExternalTrigger> {
    match part {
        OnPart::Event(name) => Some(ExternalTrigger::Event { name: name.clone() }),
        OnPart::Transition { .. } if case.state_observed_transition(criterion).is_some() => None,
        OnPart::Transition {
            item,
            trigger,
            machine,
            to,
            ..
        } => Some(ExternalTrigger::Transition {
            item: item.clone(),
            trigger: trigger.clone(),
            machine: machine.clone(),
            to: to.clone(),
        }),
        OnPart::DomainEvent {
            item,
            event,
            operations,
        } => Some(ExternalTrigger::DomainEvent {
            item: item.clone(),
            event: event.name.clone(),
            operations: operations.clone(),
        }),
        OnPart::Item { .. } | OnPart::CaseFile { .. } => None,
    }
}

impl ExternalTrigger {
    /// The trigger's identity within a case: two on-parts with the same key
    /// share one listener.
    fn key(&self) -> (u8, &str, &str) {
        match self {
            Self::Event { name } => (0, "", name),
            Self::Transition { item, trigger, .. } => (1, item, trigger),
            Self::DomainEvent { item, event, .. } => (2, item, event),
        }
    }

    /// The listener's base id, before clash suffixing.
    fn base_id(&self) -> String {
        match self {
            Self::Event { name } => format!("on_event_{name}"),
            Self::Transition { item, trigger, .. } => format!("on_transition_{item}_{trigger}"),
            Self::DomainEvent { item, event, .. } => format!("on_domain_event_{item}_{event}"),
        }
    }
}

/// Every external trigger of one case with its listener id, in first-use
/// order (plan items in declaration order, entry before exit criteria,
/// on-parts in order). The one naming source the lowering and
/// [`external_listeners`] share.
fn case_listeners(case: &CaseDef) -> Vec<ExternalListener> {
    let mut taken: std::collections::BTreeSet<String> = case
        .plan_items
        .iter()
        .map(|item| item.name.clone())
        .chain(case.case_file.iter().map(|item| item.name.clone()))
        .chain(std::iter::once(format!("{}_plan", case.name)))
        .collect();
    let mut listeners: Vec<ExternalListener> = Vec::new();
    for item in &case.plan_items {
        for criterion in item.entry.iter().chain(&item.exit) {
            for part in &criterion.on_parts {
                let Some(trigger) = external_trigger(case, criterion, part) else {
                    continue;
                };
                if listeners
                    .iter()
                    .any(|known| known.trigger.key() == trigger.key())
                {
                    continue;
                }
                let base = trigger.base_id();
                let mut listener = base.clone();
                let mut suffix = 2;
                while taken.contains(&listener) {
                    listener = format!("{base}_{suffix}");
                    suffix += 1;
                }
                taken.insert(listener.clone());
                listeners.push(ExternalListener {
                    case: case.name.clone(),
                    listener,
                    trigger,
                });
            }
        }
    }
    listeners
}

// --- engine-shaped emission types ---------------------------------------------

/// The engine `CaseDefinition` (snake_case, its wire shape).
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineCase {
    id: String,
    name: String,
    case_file_model: EngineCaseFileModel,
    plan_model: EnginePlanModel,
    roles: BTreeMap<String, EngineRole>,
}

/// The engine `CaseFileModel`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineCaseFileModel {
    items: BTreeMap<String, EngineCaseFileItem>,
    children: Vec<String>,
}

/// The engine `CaseFileItemDefinition`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineCaseFileItem {
    id: String,
    name: String,
    multiplicity: &'static str,
    children: Vec<String>,
    properties: Vec<EngineProperty>,
}

/// The engine `PropertyDefinition`.
#[derive(Clone, Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineProperty {
    name: String,
    type_name: String,
}

/// The engine `CasePlanModel` (the root stage).
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EnginePlanModel {
    id: String,
    name: String,
    plan_items: BTreeMap<String, EnginePlanItem>,
    sentries: BTreeMap<String, EngineSentry>,
    planning_tables: BTreeMap<String, EnginePlanningTable>,
    discretionary_items: BTreeMap<String, EngineDiscretionaryItem>,
    applicability_rules: BTreeMap<String, EngineApplicabilityRule>,
    auto_complete: bool,
}

/// The engine `PlanItemDefinition`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EnginePlanItem {
    id: String,
    name: String,
    kind: EngineKind,
    entry_criteria: Vec<EngineCriterion>,
    exit_criteria: Vec<EngineCriterion>,
    control: Option<EngineControl>,
}

/// The engine `PlanItemKind` (externally tagged, PascalCase variants).
#[derive(Serialize)]
enum EngineKind {
    /// A task; the payload is the engine `TaskDefinition`.
    Task(EngineTask),
    /// A stage; the payload is the engine `StageDefinition`.
    Stage(EngineStage),
    /// A milestone (the engine `MilestoneDefinition` is empty).
    Milestone {},
    /// An event listener; the payload is the engine
    /// `EventListenerDefinition` (pherolang#464).
    EventListener(EngineEventListener),
}

/// The engine `EventListenerDefinition` (externally tagged).
#[derive(Serialize)]
enum EngineEventListener {
    /// A host-raised listener: `"User"` — the bridge for external triggers
    /// (pherolang#452).
    User,
    /// A timer listener: `{"Timer": {"duration_iso": "PT72H"}}`.
    Timer {
        /// The ISO-8601 duration.
        duration_iso: String,
    },
}

/// The engine `TaskDefinition`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineTask {
    task_type: &'static str,
    required_role: Option<String>,
    planning_mode: &'static str,
    composition: Option<EngineComposition>,
}

/// The engine `TaskComposition` (externally tagged).
#[derive(Serialize)]
enum EngineComposition {
    /// The engine `ProcessTaskDefinition`.
    Process(EngineProcess),
}

/// The engine `ProcessTaskDefinition`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineProcess {
    process_ref: String,
    is_blocking: bool,
    mappings: Vec<EngineMapping>,
}

/// The engine `ParameterMapping` (pherolang#467): a resolved parameter
/// binding of the artifact — the invoked side's parameter, the case-file
/// item, and a FEEL `value.<path>` transformation when a feature of the
/// item supplies the value.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineMapping {
    direction: &'static str,
    parameter: String,
    case_file_item: String,
    transformation: Option<EngineExpression>,
}

impl EngineMapping {
    /// One mapping from a resolved [`ParameterSource`].
    fn of(direction: &'static str, source: &ParameterSource) -> Self {
        Self {
            direction,
            parameter: source.parameter.clone(),
            case_file_item: source.item.clone(),
            transformation: source.path.as_ref().map(|path| EngineExpression {
                language: "Feel",
                source: format!("value.{path}"),
            }),
        }
    }
}

/// The engine `StageDefinition`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineStage {
    children: Vec<String>,
    auto_complete: bool,
}

/// The engine `PlanItemControl`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineControl {
    manual_activation_rule: Option<EngineRule>,
    required_rule: Option<EngineRule>,
    repetition_rule: Option<EngineRule>,
}

/// The engine `Rule` (a `null` condition is always TRUE).
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineRule {
    condition: Option<EngineExpression>,
}

impl EngineRule {
    /// The always-TRUE rule (`condition: null`).
    fn no_condition() -> Self {
        Self { condition: None }
    }
}

/// The engine `Expression` (`{"language": "Feel", "source": "..."}`).
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineExpression {
    language: &'static str,
    source: String,
}

/// The engine `Sentry`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineSentry {
    id: String,
    on_parts: Vec<EngineOnPart>,
    if_part: Option<EngineExpression>,
}

/// The engine `OnPart` (externally tagged, PascalCase variants).
#[derive(Serialize)]
enum EngineOnPart {
    /// A plan item standard event.
    PlanItem {
        /// The watched plan item.
        source: String,
        /// The watched standard event (PascalCase).
        event: &'static str,
    },
    /// A case-file item transition.
    CaseFileItem {
        /// The watched case-file item.
        source: String,
        /// The watched transition (PascalCase).
        transition: &'static str,
    },
}

/// The engine `Criterion`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineCriterion {
    id: String,
    sentry_ref: String,
}

/// The engine `Role`.
#[derive(Serialize)]
struct EngineRole {
    id: String,
    name: String,
}

/// The engine `PlanningTable`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EnginePlanningTable {
    id: String,
    name: String,
    context: EnginePlanningContext,
    items: Vec<String>,
    applicability_rules: Vec<String>,
    authorized_roles: Vec<String>,
}

/// The engine `PlanningTableContext` (externally tagged).
#[derive(Serialize)]
enum EnginePlanningContext {
    /// The table of a stage (the root stage included).
    Stage(String),
}

/// The engine `DiscretionaryItem`.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
struct EngineDiscretionaryItem {
    id: String,
    name: String,
    definition_ref: String,
    authorized_roles: Vec<String>,
    applicability_rules: Vec<String>,
}

/// The engine `ApplicabilityRule` (never emitted by v1).
#[derive(Serialize)]
struct EngineApplicabilityRule {}

// --- emission -------------------------------------------------------------------

/// The per-case emitter: walks the artifact once, building the engine
/// shape.
struct CaseDefinitionEmitter<'a> {
    case: &'a CaseDef,
    /// Feature lookups for case-file item properties: class qualified name
    /// → its attribute features.
    classes: BTreeMap<String, Vec<EngineProperty>>,
    /// Enum literal lookups for `when` translation: enum simple name → its
    /// literal names, across every domain package (pherolang#504).
    enums: BTreeMap<String, Vec<String>>,
    plan_items: BTreeMap<String, EnginePlanItem>,
    sentries: BTreeMap<String, EngineSentry>,
    planning_tables: BTreeMap<String, EnginePlanningTable>,
    discretionary_items: BTreeMap<String, EngineDiscretionaryItem>,
    /// The case's external triggers → their generated listener ids.
    listeners: Vec<ExternalListener>,
}

impl<'a> CaseDefinitionEmitter<'a> {
    fn new(case: &'a CaseDef, domains: &'a Model) -> Self {
        let mut classes = BTreeMap::new();
        let mut enums: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for package in &domains.packages {
            for enum_def in &package.enums {
                enums
                    .entry(enum_def.name.clone())
                    .or_default()
                    .extend(enum_def.literals.iter().map(|literal| literal.name.clone()));
            }
            for class in &package.classes {
                let properties = class
                    .features
                    .iter()
                    .filter(|feature| matches!(feature.kind, phero_ir::FeatureKind::Attribute))
                    .map(|feature| EngineProperty {
                        name: feature.name.clone(),
                        type_name: type_name(&feature.type_),
                    })
                    .collect();
                classes.insert(format!("{}::{}", package.name, class.name), properties);
            }
        }
        Self {
            case,
            classes,
            enums,
            plan_items: BTreeMap::new(),
            sentries: BTreeMap::new(),
            planning_tables: BTreeMap::new(),
            discretionary_items: BTreeMap::new(),
            listeners: case_listeners(case),
        }
    }

    fn emit(mut self) -> Result<EngineCase, GenerateError> {
        let case_name = &self.case.name;
        let root_id = format!("{case_name}_plan");

        // Case file: items keyed by name, all roots (v1 case files are flat).
        let mut items = BTreeMap::new();
        let mut children = Vec::new();
        for item in &self.case.case_file {
            children.push(item.name.clone());
            items.insert(item.name.clone(), self.case_file_item(item)?);
        }

        // Plan items, depth-first (the artifact's flat graph): discretionary
        // tasks leave their stage's children and become planning entries.
        for item in &self.case.plan_items {
            self.plan_item(case_name, &root_id, item)?;
        }

        // The root stage itself (the engine models the case plan as one).
        // Its children are the case's root plan items — the ones no stage
        // lists — minus discretionary tasks, which plan at runtime.
        let mut staged: Vec<&str> = Vec::new();
        for item in &self.case.plan_items {
            if let PlanItemKind::Stage(stage) = &item.kind {
                staged.extend(stage.children.iter().map(String::as_str));
            }
        }
        let mut root_children: Vec<String> = self
            .case
            .plan_items
            .iter()
            .filter(|item| !item.discretionary_planning() && !staged.contains(&item.name.as_str()))
            .map(|item| item.name.clone())
            .collect();

        // External triggers: one host-raised `User` listener each, a child
        // of the root stage so it is armed for the whole case.
        for listener in &self.listeners {
            root_children.push(listener.listener.clone());
            self.plan_items.insert(
                listener.listener.clone(),
                EnginePlanItem {
                    id: listener.listener.clone(),
                    name: listener.listener.clone(),
                    kind: EngineKind::EventListener(EngineEventListener::User),
                    entry_criteria: Vec::new(),
                    exit_criteria: Vec::new(),
                    control: None,
                },
            );
        }
        self.plan_items.insert(
            root_id.clone(),
            EnginePlanItem {
                id: root_id.clone(),
                name: case_name.clone(),
                kind: EngineKind::Stage(EngineStage {
                    children: root_children,
                    auto_complete: true,
                }),
                entry_criteria: Vec::new(),
                exit_criteria: Vec::new(),
                control: None,
            },
        );

        let roles = self
            .case
            .roles
            .iter()
            .map(|role| {
                (
                    role.name.clone(),
                    EngineRole {
                        id: role.name.clone(),
                        name: role.name.clone(),
                    },
                )
            })
            .collect();

        Ok(EngineCase {
            id: case_name.clone(),
            name: case_name.clone(),
            case_file_model: EngineCaseFileModel { items, children },
            plan_model: EnginePlanModel {
                id: root_id,
                name: case_name.clone(),
                plan_items: self.plan_items,
                sentries: self.sentries,
                planning_tables: self.planning_tables,
                discretionary_items: self.discretionary_items,
                applicability_rules: BTreeMap::new(),
                auto_complete: true,
            },
            roles,
        })
    }

    /// One case-file item: multiplicity mapped to the engine's vocabulary,
    /// properties = the domain class's attribute features (unknown class →
    /// none — the compile-time check is the authority).
    fn case_file_item(&self, item: &CaseFileItem) -> Result<EngineCaseFileItem, GenerateError> {
        let multiplicity = match (item.multiplicity.lower, &item.multiplicity.upper) {
            (0, phero_ir::Upper::Finite(1)) => "ZeroOrOne",
            (1, phero_ir::Upper::Finite(1)) => "One",
            (0, phero_ir::Upper::Unbounded) => "ZeroOrMore",
            (1, phero_ir::Upper::Unbounded) => "OneOrMore",
            (lower, upper) => {
                return Err(GenerateError::UnsupportedMultiplicity {
                    case: self.case.name.clone(),
                    item: item.name.clone(),
                    lower,
                    upper: match upper {
                        phero_ir::Upper::Finite(n) => n.to_string(),
                        phero_ir::Upper::Unbounded => "*".to_string(),
                    },
                })
            }
        };
        let properties = match item.ty.qualified_name() {
            Some(qualified) => self.classes.get(&qualified).cloned().unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(EngineCaseFileItem {
            id: item.name.clone(),
            name: item.name.clone(),
            multiplicity,
            children: Vec::new(),
            properties,
        })
    }

    /// One plan item: the kind mapping, its criteria as generated sentries,
    /// and — for discretionary tasks — the planning entries.
    fn plan_item(
        &mut self,
        case: &str,
        root_id: &str,
        item: &PlanItem,
    ) -> Result<(), GenerateError> {
        let kind = match &item.kind {
            PlanItemKind::Task(task) => {
                let discretionary = item.planning == PlanningMode::Manual;
                // A decision task lowers exactly like a service task: a
                // `Process` composition keyed by the authored `invokes`
                // qualified name (the decision-task executor registry's
                // `processRef`), its resolved input sources and output
                // targets as the engine's parameter mappings (pherolang#467).
                match &item.decision_task {
                    Some(binding) => EngineKind::Task(EngineTask {
                        task_type: "Process",
                        required_role: None,
                        planning_mode: if discretionary { "Automatic" } else { "None" },
                        composition: Some(EngineComposition::Process(EngineProcess {
                            process_ref: binding.invokes.clone(),
                            is_blocking: true,
                            // Blocking, so output mappings are allowed
                            // (Table 5.39).
                            mappings: binding
                                .input_sources
                                .iter()
                                .map(|source| EngineMapping::of("Input", source))
                                .chain(
                                    binding
                                        .output_targets
                                        .iter()
                                        .map(|target| EngineMapping::of("Output", target)),
                                )
                                .collect(),
                        })),
                    }),
                    None => EngineKind::Task(EngineTask {
                        task_type: "User",
                        required_role: task.performer.clone(),
                        planning_mode: if discretionary { "Automatic" } else { "None" },
                        composition: None,
                    }),
                }
            }
            PlanItemKind::Service(service) => EngineKind::Task(EngineTask {
                task_type: "Process",
                required_role: None,
                planning_mode: "None",
                composition: Some(EngineComposition::Process(EngineProcess {
                    process_ref: service.execute.clone(),
                    is_blocking: true,
                    mappings: service
                        .parameters
                        .iter()
                        .map(|source| EngineMapping::of("Input", source))
                        .collect(),
                })),
            }),
            PlanItemKind::Milestone => EngineKind::Milestone {},
            PlanItemKind::Timer(timer) => {
                if let Some(count) = timer.repeat {
                    return Err(GenerateError::TimerRepetition {
                        case: case.to_string(),
                        item: item.name.clone(),
                        count,
                    });
                }
                if calendar_dependent(&timer.duration) {
                    return Err(GenerateError::TimerCalendarUnit {
                        case: case.to_string(),
                        item: item.name.clone(),
                        duration: timer.duration.clone(),
                    });
                }
                EngineKind::EventListener(EngineEventListener::Timer {
                    duration_iso: timer.duration.clone(),
                })
            }
            PlanItemKind::Stage(stage) => EngineKind::Stage(EngineStage {
                // Discretionary children plan at runtime; they are not part
                // of the containment tree.
                children: stage
                    .children
                    .iter()
                    .filter(|name| {
                        !self.case.plan_items.iter().any(|candidate| {
                            candidate.name == **name && candidate.planning == PlanningMode::Manual
                        })
                    })
                    .cloned()
                    .collect(),
                auto_complete: false,
            }),
        };

        // Control rules. `auto;` is an explicit FALSE manual activation
        // rule (auto-start); it is not applicable to milestones.
        // `auto;` on a milestone is rejected outright: the manual
        // activation rule is not applicable to milestones (CMMN 1.1 Table
        // 5.55; the engine validates it as `ForbiddenRule`).
        if matches!(item.kind, PlanItemKind::Milestone)
            && item
                .control
                .as_ref()
                .is_some_and(|control| control.manual_activation.is_some())
        {
            return Err(GenerateError::MilestoneAutoActivation {
                case: case.to_string(),
                item: item.name.clone(),
            });
        }
        let control = item.control.as_ref().map(|control| {
            let manual_activation_rule = control.manual_activation.map(|auto_start| EngineRule {
                condition: Some(EngineExpression {
                    language: "Feel",
                    source: if auto_start { "false" } else { "true" }.to_string(),
                }),
            });
            let required_rule = control.required.then(EngineRule::no_condition);
            let repetition_rule = control.repetition.then(EngineRule::no_condition);
            EngineControl {
                manual_activation_rule,
                required_rule,
                repetition_rule,
            }
        });

        let mut entry_criteria = Vec::new();
        for (index, criterion) in item.entry.iter().enumerate() {
            entry_criteria.push(self.criterion(case, &item.name, "entry", index, criterion)?);
        }
        let mut exit_criteria = Vec::new();
        for (index, criterion) in item.exit.iter().enumerate() {
            exit_criteria.push(self.criterion(case, &item.name, "exit", index, criterion)?);
        }

        // Discretionary tasks join a planning table attached to their
        // context stage (the root stage for top-level items).
        if item.planning == PlanningMode::Manual {
            let context = self
                .case
                .plan_items
                .iter()
                .find(|candidate| {
                    matches!(&candidate.kind, PlanItemKind::Stage(stage) if stage.children.contains(&item.name))
                })
                .map(|stage| stage.name.clone())
                .unwrap_or_else(|| root_id.to_string());
            let disc_id = format!("disc_{}", item.name);
            let table_id = format!("planning_{context}");
            self.discretionary_items.insert(
                disc_id.clone(),
                EngineDiscretionaryItem {
                    id: disc_id.clone(),
                    name: item.name.clone(),
                    definition_ref: item.name.clone(),
                    authorized_roles: Vec::new(),
                    applicability_rules: Vec::new(),
                },
            );
            self.planning_tables
                .entry(table_id.clone())
                .or_insert_with(|| EnginePlanningTable {
                    id: table_id.clone(),
                    name: format!("{context} planning"),
                    context: EnginePlanningContext::Stage(context),
                    items: Vec::new(),
                    applicability_rules: Vec::new(),
                    authorized_roles: Vec::new(),
                })
                .items
                .push(disc_id);
        }

        self.plan_items.insert(
            item.name.clone(),
            EnginePlanItem {
                id: item.name.clone(),
                name: item.name.clone(),
                kind,
                entry_criteria,
                exit_criteria,
                control,
            },
        );
        Ok(())
    }

    /// One criterion: a generated sentry (id `sentry_<item>_<side>_<n>`)
    /// plus the criterion referencing it.
    fn criterion(
        &mut self,
        case: &str,
        item: &str,
        side: &str,
        index: usize,
        criterion: &Criterion,
    ) -> Result<EngineCriterion, GenerateError> {
        let mut on_parts = Vec::new();
        // A machine transition observable through the case file
        // (pherolang#452): watch the item's `update` and test the state.
        let case_def: &'a CaseDef = self.case;
        let observed = case_def.state_observed_transition(criterion);
        let mut state_test = None;
        for part in &criterion.on_parts {
            // A trigger outside the case: watch its host-raised listener.
            if let Some(trigger) = external_trigger(case_def, criterion, part) {
                on_parts.push(EngineOnPart::PlanItem {
                    source: self.listener_id(&trigger),
                    event: plan_item_transition(PlanItemTransition::Occur),
                });
                continue;
            }
            on_parts.push(match part {
                OnPart::Transition { .. } if observed.is_some() => {
                    let Some((source, machine, to)) = observed else {
                        unreachable!("guarded above");
                    };
                    state_test = Some(format!(
                        "{}.{machine} = \"{}\"",
                        source.name,
                        to.replace('\\', "\\\\").replace('"', "\\\"")
                    ));
                    EngineOnPart::CaseFileItem {
                        source: source.name.clone(),
                        transition: case_file_transition(CaseFileTransition::Update),
                    }
                }
                OnPart::Item {
                    item: source,
                    event,
                } => EngineOnPart::PlanItem {
                    source: source.clone(),
                    event: plan_item_transition(*event),
                },
                OnPart::CaseFile {
                    item: source,
                    transition,
                } => EngineOnPart::CaseFileItem {
                    source: source.clone(),
                    transition: case_file_transition(*transition),
                },
                OnPart::Event(_) | OnPart::Transition { .. } | OnPart::DomainEvent { .. } => {
                    unreachable!("external_trigger covers every external on-part")
                }
            });
        }
        let when = match &criterion.when {
            Some(text) => Some(self.translate_when(case, item, text)?),
            None => None,
        };
        let if_part = match (state_test, when) {
            (Some(state), Some(when)) => Some(format!("({state}) and ({when})")),
            (state, when) => state.or(when),
        }
        .map(|source| EngineExpression {
            language: "Feel",
            source,
        });
        let sentry_id = format!("sentry_{item}_{side}_{index}");
        self.sentries.insert(
            sentry_id.clone(),
            EngineSentry {
                id: sentry_id.clone(),
                on_parts,
                if_part,
            },
        );
        Ok(EngineCriterion {
            id: format!("crit_{item}_{side}_{index}"),
            sentry_ref: sentry_id,
        })
    }

    /// The generated listener id of an external trigger (see
    /// [`case_listeners`], which covers every trigger of the case).
    fn listener_id(&self, trigger: &ExternalTrigger) -> String {
        self.listeners
            .iter()
            .find(|listener| listener.trigger.key() == trigger.key())
            .map_or_else(|| trigger.base_id(), |listener| listener.listener.clone())
    }

    /// Translates one `when` condition's phero-expr text into FEEL, within
    /// the documented subset.
    fn translate_when(&self, case: &str, item: &str, text: &str) -> Result<String, GenerateError> {
        let Some(ast) = phero_expr_parse(text) else {
            return Err(GenerateError::Untranslatable {
                case: case.to_string(),
                item: item.to_string(),
                reason: format!("`{text}` does not parse"),
            });
        };
        let scope = FeelScope {
            plan_items: self
                .case
                .plan_items
                .iter()
                .map(|candidate| candidate.name.clone())
                .collect(),
            case_file: self
                .case
                .case_file
                .iter()
                .map(|candidate| candidate.name.clone())
                .collect(),
            enums: &self.enums,
        };
        let mut out = String::new();
        translate(&ast, case, item, &scope, &mut out).map(|_| out)
    }
}

/// `true` when the plan item plans at runtime (the discretionary flag).
trait DiscretionaryPlanning {
    fn discretionary_planning(&self) -> bool;
}

impl DiscretionaryPlanning for PlanItem {
    fn discretionary_planning(&self) -> bool {
        self.planning == PlanningMode::Manual
    }
}

/// Maps a pherolang plan-item transition onto the engine's PascalCase
/// spelling. `fail` is the engine's `Fault` (Table 5.31).
fn plan_item_transition(transition: PlanItemTransition) -> &'static str {
    match transition {
        PlanItemTransition::Create => "Create",
        PlanItemTransition::Enable => "Enable",
        PlanItemTransition::Start => "Start",
        PlanItemTransition::Complete => "Complete",
        PlanItemTransition::Terminate => "Terminate",
        PlanItemTransition::Fail => "Fault",
        PlanItemTransition::Occur => "Occur",
    }
}

/// Maps a pherolang case-file transition onto the engine's PascalCase
/// spelling.
fn case_file_transition(transition: CaseFileTransition) -> &'static str {
    match transition {
        CaseFileTransition::Create => "Create",
        CaseFileTransition::Update => "Update",
        CaseFileTransition::Delete => "Delete",
        CaseFileTransition::AddChild => "AddChild",
        CaseFileTransition::RemoveChild => "RemoveChild",
    }
}

/// The engine-visible property type name of a domain type: FEEL builtin
/// names for primitives, the qualified name for named types.
fn type_name(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Primitive(primitive) => match primitive {
            PrimitiveType::String => "string".to_string(),
            PrimitiveType::Boolean => "boolean".to_string(),
            PrimitiveType::Int
            | PrimitiveType::Long
            | PrimitiveType::Short
            | PrimitiveType::Float
            | PrimitiveType::Double
            | PrimitiveType::Byte
            | PrimitiveType::Char => "number".to_string(),
            PrimitiveType::Date => "date".to_string(),
        },
        other => other.qualified_name().unwrap_or_default(),
    }
}

use phero_expr::ast::{AlgebraKind, BinOp, ExprKind, UnOp};
use phero_expr::Expr;

/// Parses the when text with phero-expr; `None` when the text does not parse
/// (a compile-time guarantee — the backend reports it as untranslatable).
fn phero_expr_parse(text: &str) -> Option<Expr> {
    phero_expr::parse(text).ast
}

/// When `lhs`/`rhs` compare a **case-file item itself** (bare `x` or
/// `case_file.x`) against the `null` literal, in either order, the item
/// expression. Navigation below an item (`x.y == null`) is an ordinary
/// comparison: a missing key reads as FEEL `null` in the engine's scope.
fn absence_test<'a>(lhs: &'a Expr, rhs: &'a Expr) -> Option<&'a Expr> {
    let is_item = |expr: &Expr| match &expr.kind {
        ExprKind::Name(_) => true,
        ExprKind::FeatureAccess {
            receiver,
            optional_safe: false,
            ..
        } => matches!(&receiver.kind, ExprKind::Name(root) if root == "case_file"),
        _ => false,
    };
    match (&lhs.kind, &rhs.kind) {
        (_, ExprKind::Null) if is_item(lhs) => Some(lhs),
        (ExprKind::Null, _) if is_item(rhs) => Some(rhs),
        _ => None,
    }
}

/// The names a `when` condition's translation distinguishes: plan items (a
/// named engine-gap rejection), case-file items (the engine's scope keys),
/// and the domain enums whose `EnumName.Member` literals lower to FEEL
/// strings.
struct FeelScope<'a> {
    plan_items: Vec<String>,
    case_file: Vec<String>,
    enums: &'a BTreeMap<String, Vec<String>>,
}

impl FeelScope<'_> {
    fn is_plan_item(&self, name: &str) -> bool {
        self.plan_items.iter().any(|known| known == name)
    }

    /// `EnumName.Member` naming a declared literal of a domain enum, when
    /// `root` is not shadowed by a case-file item or a plan item.
    fn enum_literal(&self, root: &str, member: &str) -> bool {
        !self.case_file.iter().any(|known| known == root)
            && !self.is_plan_item(root)
            && self
                .enums
                .get(root)
                .is_some_and(|literals| literals.iter().any(|literal| literal == member))
    }
}

/// Renders one phero-expr AST node into FEEL text.
fn translate(
    ast: &Expr,
    case: &str,
    item: &str,
    scope: &FeelScope<'_>,
    out: &mut String,
) -> Result<(), GenerateError> {
    let fail = |reason: String| GenerateError::Untranslatable {
        case: case.to_string(),
        item: item.to_string(),
        reason,
    };
    match &ast.kind {
        ExprKind::Int(value) => out.push_str(&value.to_string()),
        ExprKind::Float(value) => out.push_str(&format!("{value}")),
        ExprKind::String(text) => push_feel_string(text, out),
        ExprKind::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        ExprKind::Null => out.push_str("null"),
        ExprKind::Date { text, .. } => {
            out.push_str("date(\"");
            out.push_str(text);
            out.push_str("\")");
        }
        ExprKind::Name(name) => {
            if scope.is_plan_item(name) {
                return Err(GenerateError::PlanItemPredicate {
                    case: case.to_string(),
                    item: item.to_string(),
                    reference: name.clone(),
                });
            }
            out.push_str(name);
        }
        ExprKind::FeatureAccess {
            receiver,
            name,
            optional_safe,
        } => {
            // `a?.b` lowers to plain `a.b`: FEEL path navigation is already
            // null-propagating, and the engine surfaces an uncreated
            // case-file item as `{}`, whose missing keys read as `null`
            // (pherolang#504).
            // `case_file.x` and bare `x` both denote the case-file item; the
            // engine's scope keys are the item names.
            if let ExprKind::Name(root) = &receiver.kind {
                if root == "case_file" {
                    out.push_str(&name.value);
                    return Ok(());
                }
                // `EnumName.Member` is a literal: the engine's scope holds
                // enum values as their literal name (the wire form), so the
                // FEEL spelling is that string (pherolang#504).
                if !*optional_safe && scope.enum_literal(root, &name.value) {
                    push_feel_string(&name.value, out);
                    return Ok(());
                }
                if scope.is_plan_item(root) {
                    return Err(GenerateError::PlanItemPredicate {
                        case: case.to_string(),
                        item: item.to_string(),
                        reference: root.clone(),
                    });
                }
            }
            translate(receiver, case, item, scope, out)?;
            out.push('.');
            out.push_str(&name.value);
        }
        ExprKind::Coalesce { value, default } => {
            // `a ?: b` → `(if a = null then b else a)` (R3; pherolang#504).
            // Parenthesised: operands are emitted without precedence
            // grouping, and the conditional must bind as one operand.
            let mut subject = String::new();
            translate(value, case, item, scope, &mut subject)?;
            let mut fallback = String::new();
            translate(default, case, item, scope, &mut fallback)?;
            out.push_str("(if ");
            out.push_str(&subject);
            out.push_str(" = null then ");
            out.push_str(&fallback);
            out.push_str(" else ");
            out.push_str(&subject);
            out.push(')');
        }
        ExprKind::Call { .. } => {
            return Err(fail("an operation call".to_string()));
        }
        ExprKind::FunctionCall { .. } => {
            return Err(fail("a free-function call".to_string()));
        }
        ExprKind::Algebra {
            receiver,
            kind,
            lambda,
            ..
        } => {
            if lambda.is_some() && !matches!(kind, AlgebraKind::Any) {
                return Err(fail(format!("`{kind}(...)` with a lambda")));
            }
            let mut inner = String::new();
            translate(receiver, case, item, scope, &mut inner)?;
            match kind {
                AlgebraKind::Size => {
                    out.push_str("count(");
                    out.push_str(&inner);
                    out.push(')');
                }
                AlgebraKind::Sum => {
                    out.push_str("sum(");
                    out.push_str(&inner);
                    out.push(')');
                }
                _ => return Err(fail(format!("`{kind}(...)`"))),
            }
        }
        ExprKind::Binary { op, lhs, rhs }
            if matches!(op, BinOp::Eq | BinOp::Ne) && absence_test(lhs, rhs).is_some() =>
        {
            // A case-file item compared against `null` is an absence test.
            // The engine's scope surfaces an uncreated item as an empty
            // context (`{}`), never `null`, so the faithful FEEL spelling
            // compares against `{}` (pherolang#432 — found by driving the
            // support case through the real engine).
            let Some(subject) = absence_test(lhs, rhs) else {
                unreachable!("guarded above");
            };
            translate(subject, case, item, scope, out)?;
            out.push_str(if matches!(op, BinOp::Eq) {
                " = {}"
            } else {
                " != {}"
            });
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let mut left = String::new();
            translate(lhs, case, item, scope, &mut left)?;
            let mut right = String::new();
            translate(rhs, case, item, scope, &mut right)?;
            let symbol = match op {
                BinOp::And => "and",
                BinOp::Or => "or",
                BinOp::Eq => "=",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
            };
            out.push_str(&left);
            out.push(' ');
            out.push_str(symbol);
            out.push(' ');
            out.push_str(&right);
        }
        ExprKind::Unary { op, expr } => {
            let mut inner = String::new();
            translate(expr, case, item, scope, &mut inner)?;
            match op {
                UnOp::Not => {
                    out.push_str("not (");
                    out.push_str(&inner);
                    out.push(')');
                }
                UnOp::Neg => {
                    out.push('-');
                    out.push_str(&inner);
                }
            }
        }
        ExprKind::If { cond, then, else_ } => {
            let mut condition = String::new();
            translate(cond, case, item, scope, &mut condition)?;
            let mut then_branch = String::new();
            translate(then, case, item, scope, &mut then_branch)?;
            let mut else_branch = String::new();
            translate(else_, case, item, scope, &mut else_branch)?;
            out.push_str("if ");
            out.push_str(&condition);
            out.push_str(" then ");
            out.push_str(&then_branch);
            out.push_str(" else ");
            out.push_str(&else_branch);
        }
        ExprKind::Lambda { .. } | ExprKind::ListLiteral(_) | ExprKind::Let { .. } => {
            return Err(fail("a lambda, list literal, or let binding".to_string()));
        }
    }
    Ok(())
}

/// Appends `text` as a quoted, escaped FEEL string literal.
fn push_feel_string(text: &str, out: &mut String) {
    out.push('"');
    out.push_str(&text.replace('\\', "\\\\").replace('"', "\\\""));
    out.push('"');
}

/// `true` when an ISO-8601 duration's date part carries a year (`Y`) or
/// month (`M`) designator — calendar-dependent lengths the engine's fixed
/// timer duration cannot represent.
fn calendar_dependent(duration: &str) -> bool {
    let date = duration.strip_prefix('P').unwrap_or(duration);
    let date = date.split_once('T').map_or(date, |(date, _)| date);
    date.contains('Y') || date.contains('M')
}
