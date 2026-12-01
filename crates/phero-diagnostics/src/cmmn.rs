//! The `driver.cmmn` band: `E0600`–`E0649`, the `.cmmn` case-management
//! surface's checks (`crates/phero-driver/src/cmmn.rs`, the rules on
//! `phero_driver::compile_cmmn_str`; pherolang#430, epic #424 CM6). Every
//! check prefixes its code onto the diagnostic message (`E0617 unknown
//! event …`); the text after the code is the pre-registry message,
//! unchanged.
//!
//! Three `.cmmn` diagnostic families deliberately carry no code from this
//! band:
//!
//! - a decision task's **version-pin** failures reuse the shared
//!   decision-link pin codes `E0252`–`E0254` (`dmn.check`) — one failure
//!   shape, one code, whichever surface carries the reference;
//! - diagnostics a shared helper emits for every artifact surface — the
//!   five-bucket import provision, case-file type resolution through the
//!   domain namespace, and the checker's raw type errors and guard lints
//!   inside a `when` — keep the shared wording of every surface that
//!   calls them.
//!
//! Claim a new code by adding a documented constant plus an `Entry` to
//! `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const CMMN_BAND: &str = "driver.cmmn";

/// `duplicate case '<name>'`.
pub const E_DUPLICATE_CASE: &str = "E0600";
/// `duplicate role '<role>' in case '<case>'`.
pub const E_DUPLICATE_ROLE: &str = "E0601";
/// `duplicate name '<name>' in case '<case>'` — plan items and case-file
/// items share one namespace per case.
pub const E_DUPLICATE_CASE_NAME: &str = "E0602";
/// `unknown actor '<actor>' on role '<role>' in case '<case>'`.
pub const E_UNKNOWN_ROLE_ACTOR: &str = "E0603";
/// `plan item '<item>' in case '<case>' cannot <be discretionary / have a
/// performer / execute an operation / invoke a decision service / declare
/// decision inputs / declare decision outputs>`.
pub const E_MISPLACED_CLAUSE: &str = "E0604";
/// `unknown role '<role>' on task '<task>' in case '<case>'`.
pub const E_UNKNOWN_PERFORMER_ROLE: &str = "E0605";
/// `unknown <input/output> '<name>' on decision task '<task>' in case
/// '<case>'`.
pub const E_UNKNOWN_DECISION_BINDING: &str = "E0606";
/// `unknown decision service '<name>' on decision task '<task>' in case
/// '<case>'`.
pub const E_UNKNOWN_DECISION_SERVICE: &str = "E0607";
/// `decision task '<task>' in case '<case>' does not declare an invokes
/// clause`.
pub const E_MISSING_INVOKES: &str = "E0608";
/// `unknown design alias '<alias>' in case '<case>'`.
pub const E_UNKNOWN_DESIGN_ALIAS: &str = "E0609";
/// `unknown service '<service>' in design '<alias>' (case '<case>')`.
pub const E_UNKNOWN_EXECUTE_SERVICE: &str = "E0610";
/// `unknown operation '<op>' on service '<service>' in design '<alias>'
/// (case '<case>')`.
pub const E_UNKNOWN_EXECUTE_OPERATION: &str = "E0611";
/// `ambiguous service '<service>' in design '<alias>' (case '<case>')`.
pub const E_AMBIGUOUS_EXECUTE_SERVICE: &str = "E0612";
/// `service '<item>' in case '<case>' does not declare an execute binding`.
pub const E_MISSING_EXECUTE: &str = "E0613";
/// `milestone '<item>' in case '<case>' cannot have exit criteria`.
pub const E_MILESTONE_EXIT_CRITERIA: &str = "E0614";
/// `unknown transition '<word>' on <case-file item / plan item> '<name>'
/// in case '<case>'`.
pub const E_UNKNOWN_TRANSITION: &str = "E0615";
/// `unknown plan item or case-file item '<name>' in case '<case>'`.
pub const E_UNKNOWN_ON_PART_SOURCE: &str = "E0616";
/// `unknown event '<event>' in case '<case>'`.
pub const E_UNKNOWN_CASE_EVENT: &str = "E0617";
/// `ambiguous event '<event>' in case '<case>'`.
pub const E_AMBIGUOUS_CASE_EVENT: &str = "E0618";
/// `invalid criterion condition: <error>`.
pub const E_INVALID_CRITERION_CONDITION: &str = "E0619";
/// `criterion condition must be boolean, found <type>`.
pub const E_NON_BOOLEAN_CRITERION_CONDITION: &str = "E0620";
/// `decision input '<input>' of service '<service>' is not supplied by the
/// bound inputs on decision task '<task>' in case '<case>'`.
pub const E_DECISION_INPUT_UNSUPPLIED: &str = "E0621";
/// `decision output '<item>' (<type>) on decision task '<task>' in case
/// '<case>' matches no output of service '<service>'`.
pub const E_DECISION_OUTPUT_UNMATCHED: &str = "E0622";
/// `invalid version '<text>' on case '<case>'` — a case's `version`
/// metadata must be a strict `MAJOR.MINOR.PATCH` (CM7, pherolang#431).
pub const E_INVALID_CASE_VERSION: &str = "E0623";
/// `unknown capability '<cap>' required by <what> in case '<case>'` — a
/// `requires:` clause names a capability no provided `.actor` model declares
/// (CM3, pherolang#427).
pub const E_UNKNOWN_CASE_CAPABILITY: &str = "E0624";
/// `role '<role>' (actor '<actor>') performing '<item>' in case '<case>' is
/// not granted capability '<cap>'` — the performer's actor holds no permit
/// for the capability the work requires (CM3).
pub const E_PERFORMER_NOT_GRANTED: &str = "E0625";
/// `service '<item>' in case '<case>' executes '<op>', which requires
/// capability '<cap>' that no case role's actor holds` — a lint: the case
/// cannot reach the executed operation's capability (CM3).
pub const E_SERVICE_CAPABILITY_UNREACHABLE: &str = "E0626";
/// `plan item '<item>' in case '<case>' cannot require a capability` — a
/// `requires:` clause outside a human task or a discretionary item (CM3).
pub const E_MISPLACED_REQUIRES: &str = "E0627";
/// `case-file item '<item>' in case '<case>' holds a non-root aggregate
/// member` — a warning (CM2, pherolang#426): the case can hold an aggregate
/// by identity only through its root.
pub const E_CASE_FILE_NON_ROOT: &str = "E0628";
/// `plan item '<item>' in case '<case>' cannot emit events` — `emits`
/// outside a milestone (CM4, pherolang#428).
pub const E_MISPLACED_EMITS: &str = "E0629";
/// `unknown event '<event>' emitted by <what> in case '<case>'` — an `emits`
/// name no imported `.evt` contract declares (CM4).
pub const E_CASE_EMITS_UNKNOWN_EVENT: &str = "E0630";
/// `invalid start trigger '<item>.<trigger>' on case '<case>'` — a
/// `start on` member names no by-identity aggregate root's creation, machine
/// trigger, or emitted domain event (pherolang#463).
pub const E_INVALID_CASE_START: &str = "E0631";
/// `invalid timer '<timer>' in case '<case>': <reason>` — a timer's `after`
/// duration is missing or not an ISO-8601 duration, or its `repeat` count is
/// not positive (pherolang#464).
pub const E_INVALID_TIMER: &str = "E0632";
/// `timer '<timer>' in case '<case>' cannot carry <what>` — a timer event
/// listener carries no entry/exit criteria and no control flags (CMMN 1.1
/// Table 5.24/5.55; pherolang#464).
pub const E_TIMER_FORBIDDEN_MEMBER: &str = "E0633";
/// `parameter '<parameter>' of '<Service.operation>' is not bound on service
/// task '<task>' in case '<case>'` / `input binding '<entry>' on <kind>
/// '<item>' in case '<case>' does not resolve` — a service task with an
/// `inputs` clause binds every operation parameter to a case-file item
/// (pherolang#467).
pub const E_UNBOUND_SERVICE_PARAMETER: &str = "E0634";
/// *(warning)* `service task '<task>' in case '<case>' executes
/// '<Service.operation>', which has no body or delegation` — the executed
/// operation is abstract, so nothing runs when the task does
/// (pherolang#465).
pub const E_EXECUTE_ABSTRACT_OPERATION: &str = "E0635";

/// The band's registry entries, in code order.
pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_DUPLICATE_CASE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Duplicate case",
        meaning: "`duplicate case '<name>'` — two `case` declarations in one `.cmmn` file share a name (rule 2); case names are unique within the file.",
        fix: "Rename one of the cases.",
    },
    Entry {
        code: E_DUPLICATE_ROLE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Duplicate case role",
        meaning: "`duplicate role '<role>' in case '<case>'` — the case's `roles` block declares the same role twice (rule 3).",
        fix: "Remove or rename the repeated role.",
    },
    Entry {
        code: E_DUPLICATE_CASE_NAME,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Duplicate case member name",
        meaning: "`duplicate name '<name>' in case '<case>'` — plan items (stages included) and case-file items share one namespace per case (rules 4–5), so every criterion on-part resolves to exactly one member.",
        fix: "Rename the plan item or the case-file item.",
    },
    Entry {
        code: E_UNKNOWN_ROLE_ACTOR,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown role actor",
        meaning: "`unknown actor '<actor>' on role '<role>' in case '<case>'` — a role's `as` binding names an actor no provided `.actor` model declares (rule 3). The help says whether any `.actor` model was provided.",
        fix: "Import the `.actor` file that declares the actor, or fix the spelling.",
    },
    Entry {
        code: E_MISPLACED_CLAUSE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Clause on the wrong plan-item kind",
        meaning: "`plan item '<item>' in case '<case>' cannot <be discretionary / have a performer / execute an operation / invoke a decision service / declare decision inputs / declare decision outputs>` — the clause parses anywhere but belongs to one kind (rules 6, 7, 8, 11): only tasks carry a performer, only services execute, only decision tasks invoke and bind, and a milestone is never discretionary. A stray clause is a diagnosed error, never a silent drop.",
        fix: "Move the clause to a plan item of the kind it belongs to, or change the item's kind.",
    },
    Entry {
        code: E_UNKNOWN_PERFORMER_ROLE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown performer role",
        meaning: "`unknown role '<role>' on task '<task>' in case '<case>'` — a task's `performer:` names a role the case's `roles` block does not declare (rule 6).",
        fix: "Declare the role in the case's `roles` block, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_DECISION_BINDING,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown decision-task binding",
        meaning: "`unknown <input/output> '<name>' on decision task '<task>' in case '<case>'` — a decision task's `inputs`/`outputs` list names something that is not a case-file item of the same case (rule 11). The help suggests a close case-file item or lists the declared ones.",
        fix: "Bind a declared case-file item, or declare it in the case's `case_file` block.",
    },
    Entry {
        code: E_UNKNOWN_DECISION_SERVICE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown decision service",
        meaning: "`unknown decision service '<name>' on decision task '<task>' in case '<case>'` — the `invokes` clause resolves by its last segment union-wide against the provided `.dmn` models' services and no model declares it (rule 11). Validated only when decision models are provided.",
        fix: "Import the `.dmn` model that declares the service, or fix the spelling (the help suggests a close name).",
    },
    Entry {
        code: E_MISSING_INVOKES,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Decision task without invokes",
        meaning: "`decision task '<task>' in case '<case>' does not declare an invokes clause` — every decision task names the decision service it evaluates (rule 11).",
        fix: "Add `invokes <Model>.<Service>;` to the decision task.",
    },
    Entry {
        code: E_UNKNOWN_DESIGN_ALIAS,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown design alias",
        meaning: "`unknown design alias '<alias>' in case '<case>'` — an `execute` binding's first segment names no aliased `.ddd` import (rule 7).",
        fix: "Add `import \"<design>.ddd\" as <alias>` to the imports, or fix the alias.",
    },
    Entry {
        code: E_UNKNOWN_EXECUTE_SERVICE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown executed service",
        meaning: "`unknown service '<service>' in design '<alias>' (case '<case>')` — the aliased design declares no application service of that name (rule 7).",
        fix: "Name a service the design declares, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_EXECUTE_OPERATION,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown executed operation",
        meaning: "`unknown operation '<op>' on service '<service>' in design '<alias>' (case '<case>')` — the service resolves but declares no operation of that name (rule 7).",
        fix: "Name an operation the service declares, or fix the spelling.",
    },
    Entry {
        code: E_AMBIGUOUS_EXECUTE_SERVICE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Ambiguous executed service",
        meaning: "`ambiguous service '<service>' in design '<alias>' (case '<case>')` — two modules of the aliased design declare a service of that name, so the binding names no single operation (rule 7).",
        fix: "Rename one of the services in the design.",
    },
    Entry {
        code: E_MISSING_EXECUTE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Service without execute",
        meaning: "`service '<item>' in case '<case>' does not declare an execute binding` — every service plan item names the `.ddd` service operation it runs (rule 7).",
        fix: "Add `execute <Alias>.<Service>.<operation>;` to the service.",
    },
    Entry {
        code: E_MILESTONE_EXIT_CRITERIA,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Milestone with exit criteria",
        meaning: "`milestone '<item>' in case '<case>' cannot have exit criteria` — a milestone occurs once its entry criteria hold; it has no active phase to exit (rule 9).",
        fix: "Remove the `exit` criteria, or model the work as a task or stage.",
    },
    Entry {
        code: E_UNKNOWN_TRANSITION,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown on-part transition",
        meaning: "`unknown transition '<word>' on <case-file item / plan item> '<name>' in case '<case>'` — a dotted on-part's event word is not in the watched member's vocabulary (rule 9): plan items `create`/`enable`/`start`/`complete`/`terminate`/`fail`/`occur`, case-file items `create`/`update`/`delete`/`addChild`/`removeChild`.",
        fix: "Use a transition of the member's vocabulary.",
    },
    Entry {
        code: E_UNKNOWN_ON_PART_SOURCE,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown on-part source",
        meaning: "`unknown plan item or case-file item '<name>' in case '<case>'` — a dotted on-part names no member of the case's shared namespace (rule 9).",
        fix: "Name a declared plan item or case-file item, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_CASE_EVENT,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown on-part event",
        meaning: "`unknown event '<event>' in case '<case>'` — a bare on-part names an event no imported `.evt` contract declares (rule 9). The help says whether any `.evt` model was provided.",
        fix: "Import the `.evt` file that declares the event, or fix the spelling.",
    },
    Entry {
        code: E_AMBIGUOUS_CASE_EVENT,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Ambiguous on-part event",
        meaning: "`ambiguous event '<event>' in case '<case>'` — two imported `.evt` contracts declare an event of that name, so the bare on-part names no single event (rule 9).",
        fix: "Import only one contract declaring the event, or rename one of them.",
    },
    Entry {
        code: E_INVALID_CRITERION_CONDITION,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Invalid criterion condition",
        meaning: "`invalid criterion condition: <error>` — a criterion's `when (...)` if-part does not parse as a phero-expr expression (rule 10). The help names the plan item and case.",
        fix: "Fix the expression syntax (see docs/EXPRESSIONS.md).",
    },
    Entry {
        code: E_NON_BOOLEAN_CRITERION_CONDITION,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Non-boolean criterion condition",
        meaning: "`criterion condition must be boolean, found <type>` — a criterion's `when (...)` types against the synthetic case universe (rule 10) but not as a boolean.",
        fix: "Make the condition a boolean expression (compare, or test a plan item's transition predicate).",
    },
    Entry {
        code: E_DECISION_INPUT_UNSUPPLIED,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Decision input not supplied",
        meaning: "`decision input '<input>' of service '<service>' is not supplied by the bound inputs on decision task '<task>' in case '<case>'` — the decision task's bindings are checked structurally against the resolved service (rule 13, pherolang#430): every service input must be supplied by a bound input item of the same name, or by a same-named feature of a class-typed bound item, with a compatible type (equal types; any two numeric primitives agree, FEEL having one `number`). The help names a same-named value of the wrong type, or a close candidate.",
        fix: "Bind a case-file item that supplies the input (by name, or through a feature of its class), or fix the item's type.",
    },
    Entry {
        code: E_DECISION_OUTPUT_UNMATCHED,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Decision output unmatched",
        meaning: "`decision output '<item>' (<type>) on decision task '<task>' in case '<case>' matches no output of service '<service>'` — every bound output item must match one service output (rule 13, pherolang#430): a single-output decision of a compatible type, or a multi-output decision whose named components cover every feature of the item's class (same name, compatible type). The help lists the service's outputs with their types.",
        fix: "Type the case-file item to match a service output — a class whose features the decision's components cover — or bind a different item.",
    },
    Entry {
        code: E_INVALID_CASE_VERSION,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Invalid case version",
        meaning: "`invalid version '<text>' on case '<case>'` — a case's `version \"X.Y.Z\";` metadata is the compatibility contract running instances pin against (CM7, pherolang#431), so it must be a strict `MAJOR.MINOR.PATCH` of non-negative integers, the `.dmn` version shape.",
        fix: "Write the version as three dot-separated integers, e.g. `version \"1.2.0\";`.",
    },
    Entry {
        code: E_UNKNOWN_CASE_CAPABILITY,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown case capability",
        meaning: "`unknown capability '<cap>' required by <what> in case '<case>'` — a `requires:` clause on the case, a human task, or a discretionary item names a capability no provided `.actor` model declares (CM3, pherolang#427). Checked only when the case's `.actor` imports were provided.",
        fix: "Declare the capability in an imported `.actor` file, or correct the name (the help offers a close match).",
    },
    Entry {
        code: E_PERFORMER_NOT_GRANTED,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Performer not granted",
        meaning: "`role '<role>' (actor '<actor>') performing '<item>' in case '<case>' is not granted capability '<cap>'` — the work requires a capability its performer's actor cannot exercise: no `permit` reaches the actor or an `extends` ancestor (grants or delegations), or an unconditional `forbid` blocks it. A `when` guard is treated as satisfiable, the analytics convention (CM3).",
        fix: "Grant the capability to the actor (or an ancestor), bind the role to an actor that holds it, or change the performer.",
    },
    Entry {
        code: E_SERVICE_CAPABILITY_UNREACHABLE,
        band: CMMN_BAND,
        severity: Severity::Warning,
        title: "Service capability unreachable",
        meaning: "`service '<item>' in case '<case>' executes '<op>', which requires capability '<cap>' that no case role's actor holds` — the executed design operation carries a capability none of the case's role actors may exercise, so the case's automation runs under authority the case's participants do not have (CM3 lint).",
        fix: "Bind a case role to an actor granted the capability, or execute an operation the case's roles can reach.",
    },
    Entry {
        code: E_MISPLACED_REQUIRES,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Misplaced requires",
        meaning: "`plan item '<item>' in case '<case>' cannot require a capability` — a `requires:` clause belongs on the case (who may start it), a human task, or a discretionary item (who may claim/plan it); automated work carries the capabilities of what it executes (CM3).",
        fix: "Move the clause to the human task or discretionary item, or drop it.",
    },
    Entry {
        code: E_CASE_FILE_NON_ROOT,
        band: CMMN_BAND,
        severity: Severity::Warning,
        title: "Case-file item holds a non-root member",
        meaning: "`case-file item '<item>' in case '<case>' holds a non-root aggregate member` — a case refers to an aggregate **by identity** through its root (CM2, pherolang#426); a non-root member is reached through its root, never held on its own, so the item stays by-value and its lifecycle cannot be watched. The pherolang#144 warning shape: the help names the root when the design artifact knows it.",
        fix: "Type the case-file item by the aggregate root and navigate to the member.",
    },
    Entry {
        code: E_MISPLACED_EMITS,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Misplaced emits",
        meaning: "`plan item '<item>' in case '<case>' cannot emit events` — a case publishes an event when a **milestone** is reached or when the **case** completes (CM4, pherolang#428); tasks and stages emit nothing — the operations they execute carry their own emissions.",
        fix: "Move the `emits` clause to a milestone or to the case body.",
    },
    Entry {
        code: E_CASE_EMITS_UNKNOWN_EVENT,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unknown emitted event",
        meaning: "`unknown event '<event>' emitted by <what> in case '<case>'` — an `emits` name is declared by no imported `.evt` contract (CM4); the case's emissions resolve with the EV1 identity, so the contract is part of the artifact.",
        fix: "Import the `.evt` contract declaring the event, or correct the name.",
    },
    Entry {
        code: E_INVALID_CASE_START,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Invalid start trigger",
        meaning: "`invalid start trigger '<item>.<trigger>' on case '<case>'` — a `start on <item>.<trigger>;` member must name a case-file item that holds an aggregate root **by identity** (an entity design that is its aggregate's root) and, as the trigger, `create`, one of its machine's triggers, or a domain event an operation acting on it emits (pherolang#463). The engine starts nothing itself; the host starts the case when that event lands, so the event must be one the aggregate observably raises.",
        fix: "Type the item by a designed aggregate root and name `create`, a machine trigger, or an emitted event (the help lists the item's vocabulary).",
    },
    Entry {
        code: E_INVALID_TIMER,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Invalid timer",
        meaning: "`invalid timer '<timer>' in case '<case>': <reason>` — a `timer` plan item (pherolang#464) needs an `after \"<duration>\";` whose text is an ISO-8601 duration (`P[nY][nM][nW][nD][T[nH][nM][nS]]`, at least one component, e.g. `PT72H`, `P1DT12H`), and an optional `repeat <n>;` whose count is positive.",
        fix: "Write the duration as ISO-8601 (`after \"PT72H\";`) and give `repeat` a positive count.",
    },
    Entry {
        code: E_TIMER_FORBIDDEN_MEMBER,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Timer carries a forbidden member",
        meaning: "`timer '<timer>' in case '<case>' cannot carry <what>` — a timer is a CMMN event listener: it is armed while its stage is active and occurs when its duration elapses, so it carries no entry or exit criteria (Table 5.24) and no `required;`, `auto;`, or `repeats;` control rule (Table 5.55; pherolang#464).",
        fix: "Drop the member; to make work wait on the timer, give that work `entry on <Timer>.occur;`.",
    },
    Entry {
        code: E_UNBOUND_SERVICE_PARAMETER,
        band: CMMN_BAND,
        severity: Severity::Error,
        title: "Unbound service parameter",
        meaning: "`parameter '<parameter>' of '<Service.operation>' is not bound on service task '<task>' in case '<case>'` (or `input binding '<entry>' … does not resolve`) — a service task that declares an `inputs` clause binds **every** parameter of its executed operation to a case-file item (pherolang#467): an explicit `<parameter> = <item>(.<feature>)*` entry, else a listed item of the parameter's name, else a unique same-named feature of a listed item, each of a compatible type. An explicit entry must name a parameter of the operation and resolve to a compatible item or feature; on a decision task, inputs bind by name only. The resolved bindings are carried as `ServiceDef.parameters` and lowered to engine parameter mappings.",
        fix: "Add `<parameter> = <item>` (or `<item>.<feature>`) to the `inputs` list, or list the item that supplies the parameter by name.",
    },
    Entry {
        code: E_EXECUTE_ABSTRACT_OPERATION,
        band: CMMN_BAND,
        severity: Severity::Warning,
        title: "Service task executes an abstract operation",
        meaning: "`service task '<task>' in case '<case>' executes '<Service.operation>', which has no body or delegation` — the operation an `execute` binding names declares neither a statement body, a delegation (`=> Repository.op`), nor a body receiver, so the design gives the task nothing to run (pherolang#465). A warning, not an error: an abstract operation is a legitimate design-first placeholder a host may implement by hand, but a generated executor has no behavior to call.",
        fix: "Give the operation an orchestration body or a delegation in the `.ddd` design, or bind the task to an operation that has one.",
    },
];
