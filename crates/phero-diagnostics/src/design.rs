//! The `driver.design` band: `E0850`–`E0899`, the structural `.ddd` checks —
//! modules, designs, state machines, aggregates, searches, and wiring
//! (`crates/phero-driver/src/ddd/`). `driver.ddd` holds the later language
//! features (conditions, bodies, DTOs, composites) and is nearly full, so
//! the structural rules have their own band. Every check leads its message
//! with its code. Claim a new code by adding a documented constant plus an
//! `Entry` to `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const DESIGN_BAND: &str = "driver.design";

/// Duplicate name in a design.
pub const E_DUPLICATE_DESIGN_NAME: &str = "E0850";
/// Design of a non-class.
pub const E_DESIGN_TARGET_NOT_CLASS: &str = "E0851";
/// Mutable value feature.
pub const E_VALUE_NOT_READONLY: &str = "E0852";
/// Text status without a state machine.
pub const E_STATUS_WITHOUT_MACHINE: &str = "E0853";
/// Scaffold without a repository.
pub const E_SCAFFOLD_WITHOUT_REPOSITORY: &str = "E0854";
/// Entity design required.
pub const E_ENTITY_DESIGN_REQUIRED: &str = "E0855";
/// Meaningless negated flag.
pub const E_MEANINGLESS_FLAG: &str = "E0856";
/// Non-persistent entity.
pub const E_NON_PERSISTENT_ENTITY: &str = "E0857";
/// Repository on a non-root entity.
pub const E_REPOSITORY_NOT_ON_ROOT: &str = "E0858";
/// Reference into another aggregate.
pub const E_REFERENCE_ESCAPES_AGGREGATE: &str = "E0859";
/// State declared by several machines.
pub const E_AMBIGUOUS_STATE_NAME: &str = "E0860";
/// Machine bound to an unsuitable feature.
pub const E_INVALID_MACHINE_FIELD: &str = "E0861";
/// Machine without an initial state.
pub const E_MACHINE_WITHOUT_INITIAL: &str = "E0862";
/// Duplicate machine entry.
pub const E_DUPLICATE_MACHINE_ENTRY: &str = "E0863";
/// Trigger leaves a state twice.
pub const E_AMBIGUOUS_MACHINE_TRIGGER: &str = "E0864";
/// Transition out of a terminal state.
pub const E_TRANSITION_FROM_TERMINAL: &str = "E0865";
/// State outside the machine's enum.
pub const E_UNKNOWN_MACHINE_STATE: &str = "E0866";
/// Unreachable state.
pub const E_UNREACHABLE_MACHINE_STATE: &str = "E0867";
/// State with no way out.
pub const E_DEAD_END_STATE: &str = "E0868";
/// Unknown base package.
pub const E_UNKNOWN_BASE_PACKAGE: &str = "E0869";
/// Guard without a machine to read.
pub const E_CONDITION_WITHOUT_MACHINE: &str = "E0870";
/// Dependency across modules.
pub const E_CROSS_MODULE_INTERACTION: &str = "E0871";
/// Search without an entity.
pub const E_SEARCH_WITHOUT_ENTITY: &str = "E0872";
/// Invalid search pagination.
pub const E_INVALID_SEARCH_PAGINATION: &str = "E0873";
/// Invalid search field.
pub const E_INVALID_SEARCH_FIELD: &str = "E0874";
/// Invalid text field option.
pub const E_INVALID_SEARCH_OPTION: &str = "E0875";
/// Invalid document expression.
pub const E_INVALID_DOCUMENT_EXPRESSION: &str = "E0876";
/// Unknown injected dependency.
pub const E_UNKNOWN_DEPENDENCY: &str = "E0877";
/// Unknown delegation target.
pub const E_UNKNOWN_DELEGATION_TARGET: &str = "E0878";
/// Design fragment compiled alone.
pub const E_FRAGMENT_COMPILED_ALONE: &str = "E0879";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_DUPLICATE_DESIGN_NAME,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Duplicate name in a design",
        meaning: "`duplicate module`, `service`, `repository`, `search`, `operation`, or `document field '<n>'`, or `duplicate design for class '<C>'`.",
        fix: "Rename or remove one of the declarations.",
    },
    Entry {
        code: E_DESIGN_TARGET_NOT_CLASS,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Design of a non-class",
        meaning: "`design target '<T>' is <kind>, not a class`.",
        fix: "Design the class that holds the type.",
    },
    Entry {
        code: E_VALUE_NOT_READONLY,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Mutable value feature",
        meaning: "`value design '<C>': feature '<f>' is not readonly; a value object is immutable`.",
        fix: "Mark the feature `readonly` in the domain model, or design the class as an `entity`.",
    },
    Entry {
        code: E_STATUS_WITHOUT_MACHINE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Text status without a state machine",
        meaning: "`entity '<C>' field '<f>' is a bare String; status-like fields carry a state machine` — a feature named `status` or `state` typed `String` has no closed set of states.",
        fix: "Declare an enum for the states, and a `machine <f>: <Enum>` on the design.",
    },
    Entry {
        code: E_SCAFFOLD_WITHOUT_REPOSITORY,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Scaffold without a repository",
        meaning: "`scaffolded entity '<C>' declares no repository` — `scaffold` builds the operations around the repository.",
        fix: "Declare a repository on the design, or drop `scaffold`.",
    },
    Entry {
        code: E_ENTITY_DESIGN_REQUIRED,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Entity design required",
        meaning: "A repository, a machine, a search, or a persistence flag is on a class that is not designed as an `entity` in the module.",
        fix: "Design the class as an `entity`, or remove the member.",
    },
    Entry {
        code: E_MEANINGLESS_FLAG,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Meaningless negated flag",
        meaning: "`'!<flag>' is meaningless; '<flag>' defaults to off`.",
        fix: "Remove the flag.",
    },
    Entry {
        code: E_NON_PERSISTENT_ENTITY,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Non-persistent entity",
        meaning: "`flag 'nonPersistent' requires a value or dto design` — an entity is a stored record.",
        fix: "Remove the flag, or design the class as a `value` or `dto`.",
    },
    Entry {
        code: E_REPOSITORY_NOT_ON_ROOT,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Repository on a non-root entity",
        meaning: "`entity '<C>' …; only aggregate roots may declare a repository` — an aggregate is loaded and saved whole, through its root.",
        fix: "Move the operations to the root's repository.",
    },
    Entry {
        code: E_REFERENCE_ESCAPES_AGGREGATE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Reference into another aggregate",
        meaning: "`cross reference '<A>.<f>' to '<B>' escapes its aggregate rooted at '<R>'` — outside an aggregate, only its root may be referred to.",
        fix: "Refer to the aggregate root instead.",
    },
    Entry {
        code: E_AMBIGUOUS_STATE_NAME,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "State declared by several machines",
        meaning: "`ambiguous state name '<s>' in module '<m>'` — a condition could not tell which machine is meant.",
        fix: "Rename the state in one enum, or move one design to another module.",
    },
    Entry {
        code: E_INVALID_MACHINE_FIELD,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Machine bound to an unsuitable feature",
        meaning: "`machine '<f>: <E>' must bind an enum`, or it binds a feature that `does not exist` or `carries a different type`.",
        fix: "Bind an existing feature of the class with its own enum type.",
    },
    Entry {
        code: E_MACHINE_WITHOUT_INITIAL,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Machine without an initial state",
        meaning: "`machine '<f>: <E>' declares no initial state`.",
        fix: "Add `initial <State>;`.",
    },
    Entry {
        code: E_DUPLICATE_MACHINE_ENTRY,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Duplicate machine entry",
        meaning: "`duplicate terminal state '<s>'`, or `duplicate transition '<a> -> <b>'`.",
        fix: "Remove one of the entries.",
    },
    Entry {
        code: E_AMBIGUOUS_MACHINE_TRIGGER,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Trigger leaves a state twice",
        meaning: "`trigger '<t>' leaves state '<s>' more than once` — the next state would be undecided.",
        fix: "Name the triggers differently.",
    },
    Entry {
        code: E_TRANSITION_FROM_TERMINAL,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Transition out of a terminal state",
        meaning: "`terminal state '<a>' takes a transition to '<b>'`.",
        fix: "Remove the transition, or the state from `terminal`.",
    },
    Entry {
        code: E_UNKNOWN_MACHINE_STATE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "State outside the machine's enum",
        meaning: "`state '<s>' of machine '<f>' is not a literal of enum '<E>'`.",
        fix: "Use a literal of the enum, or add the literal in the domain model.",
    },
    Entry {
        code: E_UNREACHABLE_MACHINE_STATE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Unreachable state",
        meaning: "`state '<s>' is unreachable from the initial state`.",
        fix: "Add a transition into the state, or remove it.",
    },
    Entry {
        code: E_DEAD_END_STATE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "State with no way out",
        meaning: "`state '<s>' takes no transition and is not terminal`.",
        fix: "Add a transition out of the state, or list it under `terminal`.",
    },
    Entry {
        code: E_UNKNOWN_BASE_PACKAGE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Unknown base package",
        meaning: "`unknown base package '<p>'` — `base` names a package of an imported domain.",
        fix: "Correct the name (the help suggests a close one), or import the domain.",
    },
    Entry {
        code: E_CONDITION_WITHOUT_MACHINE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Guard without a machine to read",
        meaning: "`operation '<o>' of service '<s>' carries a `when` condition, but module '<m>' does not have exactly one machine-bearing design to scope it`.",
        fix: "Give the module a `machine`, or guard the repository operation of the design that has one.",
    },
    Entry {
        code: E_CROSS_MODULE_INTERACTION,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Dependency across modules",
        meaning: "`interaction between a Service in one Module and a <kind> in another Module is not allowed; go via a Service` — a module's repositories and searches are its own.",
        fix: "Inject a service of the other module, and call that.",
    },
    Entry {
        code: E_SEARCH_WITHOUT_ENTITY,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Search without an entity",
        meaning: "`search '<s>' does not declare an entity`.",
        fix: "Add `entity <Class>` to the search.",
    },
    Entry {
        code: E_INVALID_SEARCH_PAGINATION,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Invalid search pagination",
        meaning: "`pagination <word> must be at least 1`, or `pagination limit <a> exceeds the max <b>`.",
        fix: "Use positive numbers, with the limit no larger than the max.",
    },
    Entry {
        code: E_INVALID_SEARCH_FIELD,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Invalid search field",
        meaning: "A `text`, `filters`, or `sort` entry names no direct feature of the entity, or one whose type the block does not take.",
        fix: "Name a feature of the entity itself: text for `text`, plain values for `filters` and `sort`.",
    },
    Entry {
        code: E_INVALID_SEARCH_OPTION,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Invalid text field option",
        meaning: "`boost of text field '<f>' must be at least 1`, or `analyzer of text field '<f>' must not be empty`.",
        fix: "Correct or remove the option.",
    },
    Entry {
        code: E_INVALID_DOCUMENT_EXPRESSION,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Invalid document expression",
        meaning: "`invalid document expression in field '<f>': …` — the expression does not parse or type-check over the entity.",
        fix: "Fix the expression; the rules are in `docs/EXPRESSIONS.md`.",
    },
    Entry {
        code: E_UNKNOWN_DEPENDENCY,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Unknown injected dependency",
        meaning: "`unknown dependency '<d>'` — `inject` names a service, a repository, or a search of the application.",
        fix: "Correct the name (the help suggests a close one), or declare the dependency.",
    },
    Entry {
        code: E_UNKNOWN_DELEGATION_TARGET,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Unknown delegation target",
        meaning: "`unknown delegation target '<t>'`, or the target `has no operation '<o>'` — `=> <Target>.<operation>` must name one that exists.",
        fix: "Correct the name (the help suggests a close one), or declare the operation.",
    },
    Entry {
        code: E_FRAGMENT_COMPILED_ALONE,
        band: DESIGN_BAND,
        severity: Severity::Error,
        title: "Design fragment compiled alone",
        meaning: "`this file is a design fragment (no `application` declaration); compile the root that imports it`.",
        fix: "Compile the `.ddd` file that declares the `application`.",
    },
];
