//! The `dmn.check` band: `E0200`–`E0299`, the `.dmn` decision-model
//! surface's checker and the `.ddd` decision-link checks (issue
//! pherolang#78 — `crates/phero-driver/src/dmn.rs`). Every check prefixes its
//! code onto the diagnostic message (`E0200 unknown type …`). The band
//! serves a DMN 1.6-style decision-requirements graph: decisions, input
//! data, business knowledge models, and knowledge sources wired by
//! information requirements (inputs and other decisions) and authority
//! requirements (knowledge sources), exposed through decision services,
//! with logic in FEEL expressions and external markdown decision tables
//! the host provides. `E0200`–`E0216` are the `.dmn` surface's codes;
//! `E0250`–`E0251` are the `.ddd` decision-link codes, joined against
//! the decision surface at compile time, `E0252`–`E0254` are the
//! decision-link **version pin** codes (pherolang#154 — the same join,
//! resolved through a reference's `version compatible` / exact pin), and
//! `E0255` is the `.ddd` **emission-link** code, joined against the event
//! surface at compile time (pherolang#382 — an operation's `emits`
//! clause resolved against the provided `.evt` contracts).
//! `E0256`–`E0261` are the per-call `invokes` codes (pherolang#512): the
//! mapping block, the `refuse when` clause, and the `effective` selector.
//! Claim a new code by adding a documented constant plus an `Entry` to
//! `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const DMN_BAND: &str = "dmn.check";

/// `unknown type '<type>' on <what> '<name>'`.
pub const E_UNKNOWN_TYPE: &str = "E0200";
/// `unknown input or decision '<required>' required by decision
/// '<requiring>'`.
pub const E_UNKNOWN_INFORMATION_REQUIREMENT: &str = "E0201";
/// `unknown knowledge model '<required>' invoked by decision
/// '<requiring>'`.
pub const E_UNKNOWN_KNOWLEDGE_MODEL: &str = "E0202";
/// `unknown knowledge source '<required>' governed by decision
/// '<requiring>'`, or `'<requiring>' is not a decision; requirements are
/// carried by decisions`.
pub const E_UNKNOWN_KNOWLEDGE_SOURCE: &str = "E0203";
/// `duplicate <kind> '<name>'`.
pub const E_DUPLICATE_NAME: &str = "E0204";
/// `decision cycle: '<a>' -> '<b>' -> ... -> '<a>'`.
pub const E_DECISION_CYCLE: &str = "E0205";
/// `unknown <input/output/decision/knowledge model> '<name>' on decision
/// service '<service>'`.
pub const E_UNKNOWN_SERVICE_ENDPOINT: &str = "E0206";
/// `unknown element '<name>' in view '<view>'`.
pub const E_UNKNOWN_VIEW_ELEMENT: &str = "E0207";
/// `invalid FEEL expression on <what> '<name>': <error>`.
pub const E_INVALID_FEEL: &str = "E0208";
/// `decision table "<path>" was not provided`.
pub const E_TABLE_NOT_PROVIDED: &str = "E0209";
/// `decision table "<path>": <error>`.
pub const E_TABLE_ERROR: &str = "E0210";
/// `decision table "<path>" input clause '<name>' is not a declared input
/// of decision '<decision>'` / `decision table "<path>" is missing input
/// clause '<name>' required by decision '<decision>'`.
pub const E_TABLE_INPUT_MISMATCH: &str = "E0211";
/// `decision table "<path>" output clause '<name>' is not a declared
/// output of decision '<decision>'` / `decision table "<path>" has <n>
/// output clauses but decision '<decision>' declares <m>`.
pub const E_TABLE_OUTPUT_MISMATCH: &str = "E0212";
/// `unknown parameter '<param>' bound by decision '<decision>'` /
/// `decision '<decision>' does not bind parameter '<param>' of knowledge
/// model '<model>'` / `parameter '<param>' bound twice by <what> '<name>'`.
pub const E_BINDING_MISMATCH: &str = "E0213";
/// `duplicate '<word>' metadata`.
pub const E_DUPLICATE_METADATA: &str = "E0214";
/// `unknown event '<event>' emitted by decision '<decision>'`.
pub const E_UNKNOWN_EMITTED_EVENT: &str = "E0215";
/// `decision table "<path>" rule <n> <input|output> '<column>' reads
/// unknown name '<name>'; decision '<decision>' requires no such input,
/// decision, or knowledge model` — a free FEEL name in a rule cell
/// (pherolang#508).
pub const E_TABLE_UNKNOWN_NAME: &str = "E0216";
/// `unknown decision service '<name>' invoked by operation '<op>' of
/// service '<service>'`.
pub const E_UNKNOWN_INVOKED_SERVICE: &str = "E0250";
/// `unknown decision service '<name>' injected by service '<service>'`.
pub const E_UNKNOWN_INJECTED_SERVICE: &str = "E0251";
/// `decision service '<name>' is not provided at version "<pin>"
/// invoked by <context>` — no provided model declares the service at the
/// pinned version (pherolang#154).
pub const E_PINNED_VERSION_NOT_AVAILABLE: &str = "E0252";
/// `decision service '<name>' at version "<version>" is ambiguous
/// invoked by <context>: provided by '<path>', '<path>'` — two or more
/// provided models declare the same version (the exact pin's match set,
/// or the `compatible` selection's tie; pherolang#154).
pub const E_AMBIGUOUS_SERVICE_VERSION: &str = "E0253";
/// `decision service '<name>' declares no usable version invoked by
/// <context>` — the `compatible` pin has no candidate whose `version`
/// metadata is strict `X.Y.Z` (pherolang#154).
pub const E_NO_USABLE_SERVICE_VERSION: &str = "E0254";
/// `unknown event '<name>' emitted by operation '<op>' of service
/// '<service>'` — the `.ddd` emission link (pherolang#382).
pub const E_UNKNOWN_OPERATION_EMITTED_EVENT: &str = "E0255";
/// `decision service '<service>' declares no <input|output> '<name>' mapped
/// by <context>` / `<input|output> '<name>' of decision service
/// '<service>' is mapped twice by <context>` (pherolang#512).
pub const E_UNKNOWN_MAPPED_NAME: &str = "E0256";
/// `mapping target '<feature>' of decision service '<service>' is not a
/// feature of class '<class>' in <context>` (pherolang#512).
pub const E_UNKNOWN_MAPPING_TARGET: &str = "E0257";
/// `invalid refuse condition on decision service '<service>' in
/// <context>: <error>` (pherolang#512).
pub const E_INVALID_REFUSE_CONDITION: &str = "E0258";
/// `effective selector '<field>' of decision service '<service>' in
/// <context> is not a date feature of class '<class>'` (pherolang#512).
pub const E_INVALID_EFFECTIVE_SELECTOR: &str = "E0259";
/// `decision model '<path>' providing '<service>' declares no ISO
/// `effective` date, selected by <context>` (pherolang#512).
pub const E_MISSING_EFFECTIVE_DATE: &str = "E0260";
/// `decision service '<service>' has two versions effective "<date>",
/// selected by <context>: provided by '<path>', '<path>'` (pherolang#512).
pub const E_DUPLICATE_EFFECTIVE_DATE: &str = "E0261";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_UNKNOWN_TYPE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown type",
        meaning: "`unknown type '<type>' on <what> '<name>'` — the element's declared type (`<what>` is the element kind: input data, decision, knowledge-model parameter, …) names neither a FEEL builtin (`string`, `number`, `boolean`, `date`, …) nor a type the imported domain union declares.",
        fix: "Use a builtin type, import the domain that declares the type, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_INFORMATION_REQUIREMENT,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown information requirement",
        meaning: "`unknown input or decision '<required>' required by decision '<requiring>'` — the decision's information requirement names neither a declared input-data element nor another decision in the decision-requirements graph, so the decision has no source for the input it consumes. Or `'<requiring>' is not a decision; requirements are carried by decisions` — requirement lines are always the decision's perspective.",
        fix: "Declare the input data, point the requirement at a declared decision, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_KNOWLEDGE_MODEL,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown knowledge model",
        meaning: "`unknown knowledge model '<required>' invoked by decision '<requiring>'` — the decision's knowledge requirement names no declared business knowledge model, so the decision has no boxed logic to apply (the same shape fires at a `logic invoke` clause naming an unknown model). Or `'<requiring>' is not a decision; requirements are carried by decisions`.",
        fix: "Declare the knowledge model, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_KNOWLEDGE_SOURCE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown knowledge source",
        meaning: "`unknown knowledge source '<required>' governed by decision '<requiring>'` — the decision's authority requirement names no declared knowledge source; DMN models the authority behind a decision (a person, policy, or system) separately from the logic that computes it. Or `'<requiring>' is not a decision; requirements are carried by decisions`.",
        fix: "Declare the knowledge source, or fix the spelling.",
    },
    Entry {
        code: E_DUPLICATE_NAME,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Duplicate element name",
        meaning: "`duplicate <kind> '<name>'` — two elements of the same kind (decision, input data, knowledge model, knowledge source, decision service) share one name; requirements resolve by name, so every reference to it is ambiguous.",
        fix: "Rename one of the elements and update the requirements that reference it.",
    },
    Entry {
        code: E_DECISION_CYCLE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Decision cycle",
        meaning: "`decision cycle: '<a>' -> '<b>' -> ... -> '<a>'` — the information requirements form a cycle, so no decision in it can be evaluated first; the decision-requirements graph must stay acyclic (the message walks the whole loop).",
        fix: "Break the cycle — remove or redirect one requirement so the dependencies form a DAG.",
    },
    Entry {
        code: E_UNKNOWN_SERVICE_ENDPOINT,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown decision-service endpoint",
        meaning: "`unknown <input/output/decision/knowledge model> '<name>' on decision service '<service>'` — the decision service's endpoint list names an element that is not declared; a service exposes decisions (and their inputs, outputs, and knowledge models) as one invocable unit.",
        fix: "Point the endpoint at an element the model declares, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_VIEW_ELEMENT,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown view element",
        meaning: "`unknown element '<name>' in view '<view>'` — the view's element list names no declared element; a view is a decision service's projection of the graph, so it can only show what exists.",
        fix: "Point the view at a declared element, or fix the spelling.",
    },
    Entry {
        code: E_INVALID_FEEL,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Invalid FEEL expression",
        meaning: "`invalid FEEL expression on <what> '<name>': <error>` — the element's FEEL expression (FEEL is DMN's expression language for decision logic and table cells) failed to parse; the message carries the FEEL error verbatim. Conditional (`if`) expressions gate like every other expression: the pinned dsntk fork parser accepts the full DMN FEEL conditional grammar (the fork fix for dsntk-rs#14), so nothing is deferred.",
        fix: "Fix the reported FEEL error in the expression.",
    },
    Entry {
        code: E_TABLE_NOT_PROVIDED,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Decision table not provided",
        meaning: "`decision table \"<path>\" was not provided` — the model references an external markdown decision table the host bundle carries no content for (the driver stays filesystem-free; tables ride in the imports bundle, like schema imports).",
        fix: "Provide the table's markdown under its referenced path, or fix the path's spelling.",
    },
    Entry {
        code: E_TABLE_ERROR,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Decision table error",
        meaning: "`decision table \"<path>\": <error>` — the external markdown decision table was provided but could not be ingested (malformed table markdown, a hit policy the dialect does not support, …); the message carries the ingest error verbatim.",
        fix: "Fix the reported table error in the referenced markdown file.",
    },
    Entry {
        code: E_TABLE_INPUT_MISMATCH,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Decision table input mismatch",
        meaning: "`decision table \"<path>\" input clause '<name>' is not an information-required input or decision of decision '<decision>'` (or a more specific form for a misread required decision), or `decision table \"<path>\" is missing input clause '<name>' required by decision '<decision>'` — every information-required input must be a column, and every other column must read an information-required decision's result: `<decision>` when it has one output, `<decision>.<output>` when it has several. An extra clause reads data no requirement provides, a missing one leaves an input unfed.",
        fix: "Align the table's input clauses with the decision's information requirements — add the missing input column, rename a required decision's column to `<decision>` or `<decision>.<output>`, or drop the extra clause (or add the requirement it reads).",
    },
    Entry {
        code: E_TABLE_OUTPUT_MISMATCH,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Decision table output mismatch",
        meaning: "`decision table \"<path>\" output clause '<name>' is not a declared output of decision '<decision>'`, or `decision table \"<path>\" has <n> output clauses but decision '<decision>' declares <m>` — the table's output clauses and the decision's declared outputs must match one-for-one.",
        fix: "Align the table's output clauses with the decision's declared outputs — rename or drop the extra clause, add the missing one.",
    },
    Entry {
        code: E_BINDING_MISMATCH,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Knowledge-model binding mismatch",
        meaning: "`unknown parameter '<param>' bound by decision '<decision>'`, `decision '<decision>' does not bind parameter '<param>' of knowledge model '<model>'`, or `parameter '<param>' bound twice by <what> '<name>'` — an invocation (a decision's or a knowledge model's) must bind every parameter of the invoked knowledge model, and no others, exactly once, or the invocation cannot evaluate.",
        fix: "Bind exactly the knowledge model's declared parameters — add the missing binding or drop the unknown one.",
    },
    Entry {
        code: E_DUPLICATE_METADATA,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Duplicate metadata",
        meaning: "`duplicate '<word>' metadata` — the same metadata word (description, owner, …) is declared twice on one element, so the element carries two values for one attribute.",
        fix: "Keep one occurrence of the metadata word and merge the values.",
    },
    Entry {
        code: E_UNKNOWN_EMITTED_EVENT,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown emitted event",
        meaning: "`unknown event '<event>' emitted by decision '<decision>'` — the decision's `emits` block names an event no provided `.evt` contract declares; the emitted names resolve union-wide against every provided event contract (the rule-10 pooling), and a `.dmn` that emits nothing provided is the loosely-coupled record (an empty events bucket with no `.evt` imports lowers the entries as authored, unchecked).",
        fix: "Declare the event in an imported `.evt` contract, import the contract that declares it, or fix the spelling.",
    },
    Entry {
        code: E_TABLE_UNKNOWN_NAME,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown name in decision table cell",
        meaning: "`decision table \"<path>\" rule <n> <input|output> '<column>' reads unknown name '<name>'; decision '<decision>' requires no such input, decision, or knowledge model` — a rule's input or output entry reads a FEEL name that is in none of the decision's scopes: the inputs and decisions it information-requires, the knowledge models it knowledge-requires, or (as a callee) a FEEL built-in function. At evaluation such a name resolves to null, so the decision would silently compute null instead of failing.",
        fix: "Add an information requirement for the input or decision the cell reads (and an input clause for an input), a knowledge requirement for the model it invokes, or fix the spelling — a multi-word FEEL name must match the declared element name exactly.",
    },
    Entry {
        code: E_UNKNOWN_INVOKED_SERVICE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown invoked decision service",
        meaning: "`unknown decision service '<name>' invoked by operation '<op>' of service '<service>'` — the `.ddd` application service's operation invokes a decision service no provided `.dmn` model declares; the decision-link check joins the design against the decision surface.",
        fix: "Declare the decision service in a `.dmn` model, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_INJECTED_SERVICE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown injected decision service",
        meaning: "`unknown decision service '<name>' injected by service '<service>'` — the `.ddd` application service injects a decision service no provided `.dmn` model declares; the decision-link check joins the design against the decision surface.",
        fix: "Declare the decision service in a `.dmn` model, or fix the spelling.",
    },
    Entry {
        code: E_PINNED_VERSION_NOT_AVAILABLE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Pinned service version not available",
        meaning: "`decision service '<name>' is not provided at version \"<pin>\" invoked by <context>` — the reference carries an exact `version \"X.Y.Z\"` pin (pherolang#154) and no provided model declares the service at that version. The help line names the versions the bucket's same-name candidates declare (empty when none of them carries a strict `X.Y.Z` `version` metadata). The same failure shape — and the same code — fires on a `.cmmn` decision task with an exact pin (`… on decision task '<task>' in case '<case>'`).",
        fix: "Pin a version a provided model declares (the help names them), import the model that declares it, or drop the pin.",
    },
    Entry {
        code: E_AMBIGUOUS_SERVICE_VERSION,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Ambiguous service version",
        meaning: "`decision service '<name>' at version \"<version>\" is ambiguous invoked by <context>: provided by '<path>', '<path>'` — two or more provided models declare the service at the same version (pherolang#154): for an exact pin, two candidates matching the pinned version; for `version compatible`, two candidates tying at the selected highest version. The message names every declaring model's path. A `.cmmn` decision task's pin carries the same code.",
        fix: "Keep one model per version in the provided bucket, or pin a version only one of them declares.",
    },
    Entry {
        code: E_NO_USABLE_SERVICE_VERSION,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "No usable service version",
        meaning: "`decision service '<name>' declares no usable version invoked by <context>` — the reference carries a `version compatible` pin (pherolang#154) but none of the models providing the service declares a parseable `version` metadata (strict `X.Y.Z`, three numeric dot-separated parts); the models compile alone but cannot satisfy a compatibility selection. A `.cmmn` decision task's pin carries the same code.",
        fix: "Give a providing model a strict \"X.Y.Z\" `version` metadata line, or pin an exact version.",
    },
    Entry {
        code: E_UNKNOWN_OPERATION_EMITTED_EVENT,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown operation-emitted event",
        meaning: "`unknown event '<name>' emitted by operation '<op>' of service '<service>'` — the `.ddd` service operation's `emits` clause names an event no provided `.evt` contract declares; the emitted names resolve union-wide against every provided event contract (pherolang#382, the rule-10 pooling shape), and an operation that emits nothing provided is the loosely-coupled record (an empty events bucket lowers the entries as authored, unchecked — the X0003 lint channel still reports the union).",
        fix: "Declare the event in an `.evt` contract beside the design, import the contract that declares it, or fix the spelling.",
    },
    Entry {
        code: E_UNKNOWN_MAPPED_NAME,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown mapped decision name",
        meaning: "`decision service '<service>' declares no <input|output> '<name>' mapped by <context>` — an `invokes` entry's mapping block (pherolang#512) maps a name the resolved decision service does not declare: an `<input> <- <feature>` mapping must name one of the service's `inputs`, an `<output> as <feature>` mapping one of its `outputs` (a decision name, or a named output of one). The same code fires when one name is mapped twice in one block. Checked only when the compile is provided decision models.",
        fix: "Map a name the service declares (the help lists them), or drop the mapping and let the name bind by name.",
    },
    Entry {
        code: E_UNKNOWN_MAPPING_TARGET,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Unknown mapping target feature",
        meaning: "`mapping target '<feature>' of decision service '<service>' is not a feature of class '<class>' in <context>` — an `invokes` mapping (pherolang#512) reads or writes a feature the operation's record class does not declare (inherited features count). The record class is the delegation target repository's designed class, a body's receiver class, or the single domain class a declared operation returns; with no such class the target is not checked.",
        fix: "Name a feature of the class, or declare it in the domain model.",
    },
    Entry {
        code: E_INVALID_REFUSE_CONDITION,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Invalid refuse condition",
        meaning: "`invalid refuse condition on decision service '<service>' in <context>: <error>` — an `invokes ... refuse when (<expr>)` clause (pherolang#512) does not parse, or, when decision models are provided, does not type as boolean over the service's decided outputs (bound by their service spelling) and the operation's record features. It uses the `when` guard's expression subset.",
        fix: "Write a boolean phero-expr condition over the service's outputs and the record's features.",
    },
    Entry {
        code: E_INVALID_EFFECTIVE_SELECTOR,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Invalid effective selector",
        meaning: "`effective selector '<field>' of decision service '<service>' in <context> is not a date feature of class '<class>'` — an `invokes ... effective <field>` selection (pherolang#512) must name a single-valued `date` feature of the operation's record class, the value each record picks its model version by. An operation with no record class cannot select by date at all.",
        fix: "Name a `date` feature of the record class, or declare one in the domain model.",
    },
    Entry {
        code: E_MISSING_EFFECTIVE_DATE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Missing effective date",
        meaning: "`decision model '<path>' providing '<service>' declares no ISO `effective` date, selected by <context>` — every provided model version declaring a service selected with `effective <field>` (pherolang#512) must carry an `effective \"YYYY-MM-DD\"` metadata line (a real calendar date), or the selection cannot order it.",
        fix: "Give the model an `effective \"YYYY-MM-DD\"` line, or stop providing it.",
    },
    Entry {
        code: E_DUPLICATE_EFFECTIVE_DATE,
        band: DMN_BAND,
        severity: Severity::Error,
        title: "Duplicate effective date",
        meaning: "`decision service '<service>' has two versions effective \"<date>\", selected by <context>: provided by '<path>', '<path>'` — two provided model versions of a service selected with `effective <field>` (pherolang#512) share an effective date, so a record dated on or after it has no single latest version.",
        fix: "Give each version a distinct `effective` date, or provide only one of them.",
    },
];
