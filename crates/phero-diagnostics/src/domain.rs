//! The `driver.domain` band: `E0300`–`E0349`, the phero-driver `.mox`
//! checks (`crates/phero-driver/src/lower/`), and the checks every surface
//! that imports a domain shares: syntax, imports, type names, and
//! conditions. Every check leads its message with its code (`E0300
//! stripped module name …`). `E0300`/`E0301` (pherolang#177) are the
//! stripped-name uniqueness check: two classes or enums in one package
//! that strip to the same module identifier, or map to the same effective
//! table name, would collide silently downstream (one generated module path
//! or pg table overwrites the other), so the compiler rejects them. Claim a
//! new code by adding a documented constant plus an `Entry` to `ENTRIES`.

use crate::{Entry, Severity};

/// The band's registry id ([`crate::all`] entries reference it).
pub const DOMAIN_BAND: &str = "driver.domain";

/// `stripped module name '<name>' is shared by <kind> '<a>' and <kind>
/// '<b>'`.
pub const E_STRIPPED_NAME_COLLISION: &str = "E0300";
/// `table name '<name>' is shared by class '<a>' and class '<b>'`.
pub const E_TABLE_NAME_COLLISION: &str = "E0301";

/// Syntax error.
pub const E_SYNTAX_ERROR: &str = "E0302";
/// Unknown type.
pub const E_UNKNOWN_TYPE_NAME: &str = "E0303";
/// Ambiguous type.
pub const E_AMBIGUOUS_TYPE_NAME: &str = "E0304";
/// Actors block used as a type.
pub const E_ACTORS_BLOCK_AS_TYPE: &str = "E0305";
/// Unsupported cross-package reference.
pub const E_CROSS_PACKAGE_REFERENCE: &str = "E0306";
/// Missing package declaration.
pub const E_MISSING_PACKAGE: &str = "E0307";
/// Duplicate package.
pub const E_DUPLICATE_PACKAGE: &str = "E0308";
/// Duplicate declaration.
pub const E_DUPLICATE_DECLARATION: &str = "E0309";
/// Duplicate feature.
pub const E_DUPLICATE_FEATURE: &str = "E0310";
/// Duplicate enum literal.
pub const E_DUPLICATE_ENUM_LITERAL: &str = "E0311";
/// Enum literal without a value.
pub const E_ENUM_LITERAL_VALUE: &str = "E0312";
/// Invalid supertype.
pub const E_INVALID_EXTENDS: &str = "E0313";
/// Inheritance cycle.
pub const E_INHERITANCE_CYCLE: &str = "E0314";
/// Reference to a non-class.
pub const E_REFERENCE_NOT_CLASS: &str = "E0315";
/// Invalid multiplicity bound.
pub const E_INVALID_MULTIPLICITY: &str = "E0316";
/// Invalid default value.
pub const E_INVALID_DEFAULT: &str = "E0317";
/// Opposite mismatch.
pub const E_OPPOSITE_MISMATCH: &str = "E0318";
/// Modifier without effect on an operation.
pub const E_OPERATION_MODIFIER: &str = "E0319";
/// Invalid body.
pub const E_INVALID_TARGET_BODY: &str = "E0320";
/// Unknown body target.
pub const E_UNKNOWN_BODY_TARGET: &str = "E0321";
/// Constraint does not apply.
pub const E_CONSTRAINT_NOT_APPLICABLE: &str = "E0322";
/// Invalid constraint value.
pub const E_INVALID_CONSTRAINT_VALUE: &str = "E0323";
/// Contradictory bounds.
pub const E_CONTRADICTORY_BOUNDS: &str = "E0324";
/// Constraint admits no enum literal.
pub const E_CONSTRAINT_EXCLUDES_ENUM: &str = "E0325";
/// Invalid example.
pub const E_INVALID_EXAMPLE: &str = "E0326";
/// Unnameable schema import.
pub const E_SCHEMA_IMPORT_NAME: &str = "E0327";
/// Import not provided.
pub const E_IMPORTED_FILE_NOT_PROVIDED: &str = "E0328";
/// Invalid schema file.
pub const E_INVALID_SCHEMA_JSON: &str = "E0329";
/// Vocabulary without a key.
pub const E_VOCABULARY_KEY_MISSING: &str = "E0330";
/// Invalid vocabulary facet type.
pub const E_VOCABULARY_FACET_TYPE: &str = "E0331";
/// Vocabulary version undetermined.
pub const E_VOCABULARY_VERSION: &str = "E0332";
/// Missing or invalid vocabulary snapshot.
pub const E_VOCABULARY_SNAPSHOT: &str = "E0333";
/// Vocabulary digest mismatch.
pub const E_VOCABULARY_DIGEST: &str = "E0334";
/// Vocabulary not reconciled with model.lock.
pub const E_VOCABULARY_NOT_LOCKED: &str = "E0335";
/// Unreadable model.lock.
pub const E_LOCKFILE_UNREADABLE: &str = "E0336";
/// Invalid condition.
pub const E_INVALID_CONDITION: &str = "E0337";
/// Condition is not boolean.
pub const E_NON_BOOLEAN_CONDITION: &str = "E0338";
/// Text compared in a guard.
pub const E_STRING_STATUS_GUARD: &str = "E0339";
/// Alias on a non-design import.
pub const E_IMPORT_ALIAS: &str = "E0340";
/// Rune namespace collides with a package.
pub const E_RUNE_NAMESPACE_COLLISION: &str = "E0341";
/// Rune function not fully lowered.
pub const E_RUNE_FUNCTION_PARTIAL: &str = "E0342";

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        code: E_STRIPPED_NAME_COLLISION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Stripped-name collision",
        meaning: "`stripped module name '<name>' is shared by <kind> '<a>' and <kind> '<b>'` — two declarations in one package (classes and/or enums) whose names strip to the same module identifier: one trailing `Type` suffix removed, then snake_case (`PayRun` and `PayRunType` both strip to `pay_run`; `TypeWriter` keeps its name). Consumers generate the same module path for both and one overwrites the other. The diagnostic spans the later declaration and names both. Pairs where either class is a containment target (some class declares a `contains` feature targeting it) are exempt — contained value objects share their owner's module downstream by design.",
        fix: "Rename one of the declarations, or give one class a distinct `table \"…\"` override when the collision is a value-object/table pairing.",
    },
    Entry {
        code: E_TABLE_NAME_COLLISION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Table-name collision",
        meaning: "`table name '<name>' is shared by class '<a>' and class '<b>'` — two classes in one package map to the same effective table name (a declared `table \"…\"` override, else the derived default), so both would generate the same pg table and one overwrites the other. The diagnostic spans the later declaration and names both. Pairs where either class is a containment target are exempt.",
        fix: "Give one of the classes a distinct `table \"…\"` override, or rename it.",
    },
    Entry {
        code: E_SYNTAX_ERROR,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Syntax error",
        meaning: "The file does not parse; the message says what the parser expected. It is the one syntax code of every surface but `.ifml` (`E0002`) and `.rosetta` (`E0500`).",
        fix: "Fix the text at the reported position, then run `pherolang fmt`.",
    },
    Entry {
        code: E_UNKNOWN_TYPE_NAME,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Unknown type",
        meaning: "`unknown type '<T>'` — a type reference names no declaration of the package (or, on an importing surface, of the imported domains) and no primitive. A use-case payload may also name an imported event.",
        fix: "Correct the name (the help suggests a close one), or declare or import the type.",
    },
    Entry {
        code: E_AMBIGUOUS_TYPE_NAME,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Ambiguous type",
        meaning: "`` ambiguous type `<T>` `` (or `ambiguous payload '<T>'`) — several imported packages or contracts declare the bare name.",
        fix: "Qualify the reference as `<package>.<Name>`.",
    },
    Entry {
        code: E_ACTORS_BLOCK_AS_TYPE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Actors block used as a type",
        meaning: "`type '<A>' is an actors block, not a data type` — an `actors` block shares the package namespace but describes authority, not data.",
        fix: "Name a class, enum, datatype, interface, or vocabulary.",
    },
    Entry {
        code: E_CROSS_PACKAGE_REFERENCE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Unsupported cross-package reference",
        meaning: "`cross-package type references are not supported yet`, `cross-package ownership is not supported: …`, or `cross-package opposites are not supported` — the reference leaves its package where the model allows only a local one.",
        fix: "Declare both classes in one package, or use a plain `refers` without an `opposite`.",
    },
    Entry {
        code: E_MISSING_PACKAGE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Missing package declaration",
        meaning: "`` missing `package` declaration `` — every `.mox` file declares the package its names live in.",
        fix: "Start the file with `package <name>`.",
    },
    Entry {
        code: E_DUPLICATE_PACKAGE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Duplicate package",
        meaning: "`duplicate package '<p>'` — two files compiled together declare the same package.",
        fix: "Merge the files, or rename one package.",
    },
    Entry {
        code: E_DUPLICATE_DECLARATION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Duplicate declaration",
        meaning: "`duplicate declaration of '<name>'`, or an `import schema` whose name is already declared or imported — a package's top-level names share one namespace.",
        fix: "Rename one of the declarations; give a schema import its own `as <Alias>`.",
    },
    Entry {
        code: E_DUPLICATE_FEATURE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Duplicate feature",
        meaning: "`duplicate feature '<f>' in class '<C>'`.",
        fix: "Rename or remove one of the features.",
    },
    Entry {
        code: E_DUPLICATE_ENUM_LITERAL,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Duplicate enum literal",
        meaning: "`duplicate enum literal '<L>' in enum '<E>'`.",
        fix: "Rename or remove one of the literals.",
    },
    Entry {
        code: E_ENUM_LITERAL_VALUE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Enum literal without a value",
        meaning: "`enum literal '<L>' requires an explicit value` — literal values are wire data, so they are written, never inferred.",
        fix: "Give the literal a value: `<L> = 0`.",
    },
    Entry {
        code: E_INVALID_EXTENDS,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid supertype",
        meaning: "`class '<C>' cannot extend '<T>'` — a class extends classes and interfaces only.",
        fix: "Extend a class or an interface, or hold the type as an attribute.",
    },
    Entry {
        code: E_INHERITANCE_CYCLE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Inheritance cycle",
        meaning: "`inheritance cycle detected: <A> extends <B> extends <A>`.",
        fix: "Remove one `extends` of the ring.",
    },
    Entry {
        code: E_REFERENCE_NOT_CLASS,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Reference to a non-class",
        meaning: "`` feature '<f>' is declared `<kind>` but type '<T>' is not a class `` — `contains`, `refers`, and `container` relate class instances.",
        fix: "Drop the keyword to declare an attribute, or name a class.",
    },
    Entry {
        code: E_INVALID_MULTIPLICITY,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid multiplicity bound",
        meaning: "`invalid multiplicity bound <n>` — a bound is an integer between 0 and 4294967295.",
        fix: "Use a bound in range, or `*` for unbounded.",
    },
    Entry {
        code: E_INVALID_DEFAULT,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid default value",
        meaning: "The default does not fit its attribute: `<form> default '<v>' on …`, `enum '<E>' has no literal '<L>'`, `vocabulary '<V>' has no entry '<k>'`, `default value '<v>' requires an enum-typed attribute`, or a default on a `date`.",
        fix: "Write a default of the attribute's type, or remove it.",
    },
    Entry {
        code: E_OPPOSITE_MISMATCH,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Opposite mismatch",
        meaning: "`opposite mismatch: '<A>.<f>' …` — the two ends of a bidirectional reference must name each other, with matching kinds and types.",
        fix: "Declare `opposite` on both features, each naming the other.",
    },
    Entry {
        code: E_OPERATION_MODIFIER,
        band: DOMAIN_BAND,
        severity: Severity::Warning,
        title: "Modifier without effect on an operation",
        meaning: "`modifier 'id' has no effect on operations` (or `'readonly'`) — the modifier describes stored attributes and is ignored here.",
        fix: "Remove the modifier.",
    },
    Entry {
        code: E_INVALID_TARGET_BODY,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid body",
        meaning: "An operation or derived body is in a form its place does not admit: `operation bodies must be per-target …`, `derived bodies must use the neutral expression language …`, `duplicate target body '<t>' …`, or `conflicting bodies for targets rust and expr`.",
        fix: "Write one body per target; a derived feature takes `{ expr { … } }`.",
    },
    Entry {
        code: E_UNKNOWN_BODY_TARGET,
        band: DOMAIN_BAND,
        severity: Severity::Warning,
        title: "Unknown body target",
        meaning: "`unknown target '<t>' (known: …)` — no backend reads a body for this target; it is carried, but nothing is generated from it.",
        fix: "Correct the target's name, or keep it for an external consumer.",
    },
    Entry {
        code: E_CONSTRAINT_NOT_APPLICABLE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Constraint does not apply",
        meaning: "The constraint does not fit its feature: `constraint '<c>' requires a <family> attribute …`, `… requires a many-valued …`, `… is only allowed on attributes …`, or constraints on a type that takes none.",
        fix: "Remove the constraint, or change the feature's type or multiplicity.",
    },
    Entry {
        code: E_INVALID_CONSTRAINT_VALUE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid constraint value",
        meaning: "`constraint '<c>' takes no value`, `… takes a quoted string …`, or `… must be non-negative` — each constraint takes one form of value.",
        fix: "Write the value in the form the message names.",
    },
    Entry {
        code: E_CONTRADICTORY_BOUNDS,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Contradictory bounds",
        meaning: "`minimum (<a>) must not exceed maximum (<b>)`, or the same for `minLength` and `maxLength` — no value satisfies both.",
        fix: "Swap or correct the bounds.",
    },
    Entry {
        code: E_CONSTRAINT_EXCLUDES_ENUM,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Constraint admits no enum literal",
        meaning: "`constraint '<c>' on attribute '<f>' admits no literal of enum '<E>'` — the attribute could never hold a value.",
        fix: "Loosen the constraint, or remove it: the enum already closes the set.",
    },
    Entry {
        code: E_INVALID_EXAMPLE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid example",
        meaning: "An `example` value is not one the attribute accepts: wrong type, outside its bounds, not a literal of its enum, or on a type that takes no example.",
        fix: "Give an example the attribute's own type and constraints admit.",
    },
    Entry {
        code: E_SCHEMA_IMPORT_NAME,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Unnameable schema import",
        meaning: "`import schema '<path>' has no file stem …` or `imported schema name '<n>' is not a valid identifier` — an import without `as` takes its name from the file.",
        fix: "Name it: `import schema \"<path>\" as <Alias>`.",
    },
    Entry {
        code: E_IMPORTED_FILE_NOT_PROVIDED,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Import not provided",
        meaning: "`imported file \"<path>\" was not provided` (or `imported schema`, `rune`, `event contract`, `decision model`) — the host found no such file, or the imported file has errors of its own.",
        fix: "Check the path, which is relative to the importing file, then fix the imported file's own errors.",
    },
    Entry {
        code: E_INVALID_SCHEMA_JSON,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid schema file",
        meaning: "`imported schema '<path>' is not valid JSON: <error>`.",
        fix: "Fix the JSON file.",
    },
    Entry {
        code: E_VOCABULARY_KEY_MISSING,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Vocabulary without a key",
        meaning: "`` vocabulary '<v>' is missing its `key` declaration `` — the key facet identifies an entry.",
        fix: "Declare one facet as the `key`.",
    },
    Entry {
        code: E_VOCABULARY_FACET_TYPE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid vocabulary facet type",
        meaning: "`facet '<f>' of vocabulary '<v>' must have a primitive type`, or it is a `date`, which facets do not support.",
        fix: "Give the facet a primitive type other than `date`.",
    },
    Entry {
        code: E_VOCABULARY_VERSION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Vocabulary version undetermined",
        meaning: "`cannot determine the version of vocabulary '<v>'`, or `multiple snapshots found …` — nothing says which snapshot to read.",
        fix: "Pin `version \"…\"` in the declaration, or run `pherolang vocab fetch`.",
    },
    Entry {
        code: E_VOCABULARY_SNAPSHOT,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Missing or invalid vocabulary snapshot",
        meaning: "`missing snapshot file '<f>' for vocabulary '<v>'`, or `vocabulary '<v>' snapshot <f> is invalid: …`.",
        fix: "Run `pherolang vocab fetch`, and commit the snapshot it writes.",
    },
    Entry {
        code: E_VOCABULARY_DIGEST,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Vocabulary digest mismatch",
        meaning: "`snapshot digest mismatch for vocabulary '<v>'` — the vendored snapshot is not the one `model.lock` recorded, so it was edited or replaced.",
        fix: "Restore the snapshot, or run `pherolang vocab fetch` to record the new one.",
    },
    Entry {
        code: E_VOCABULARY_NOT_LOCKED,
        band: DOMAIN_BAND,
        severity: Severity::Warning,
        title: "Vocabulary not reconciled with model.lock",
        meaning: "`vocabulary '<v>' is not pinned`, or it `uses version '<a>', but model.lock pins '<b>'` — the build works but is not reproducible.",
        fix: "Run `pherolang vocab fetch`.",
    },
    Entry {
        code: E_LOCKFILE_UNREADABLE,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Unreadable model.lock",
        meaning: "`cannot read model.lock: <error>`.",
        fix: "Restore the file from version control, or run `pherolang vocab fetch` to write a new one.",
    },
    Entry {
        code: E_INVALID_CONDITION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Invalid condition",
        meaning: "A `when`, `forbid`, policy, filter, or guard condition does not parse or does not type-check. The message carries the expression error. `.cmmn` criteria use `E0619` and decision refusals `E0258`.",
        fix: "Fix the expression; the rules are in `docs/EXPRESSIONS.md`.",
    },
    Entry {
        code: E_NON_BOOLEAN_CONDITION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Condition is not boolean",
        meaning: "`… must be boolean, found <ty>` — a condition decides, so it must type as `boolean`.",
        fix: "Compare the value: `count > 0` instead of `count`.",
    },
    Entry {
        code: E_STRING_STATUS_GUARD,
        band: DOMAIN_BAND,
        severity: Severity::Warning,
        title: "Text compared in a guard",
        meaning: "A guard compares a `String` with a text literal. A misspelled literal would silently never match, where an enum would be checked.",
        fix: "Declare an enum for the value, and compare with `<Enum>.<Literal>`.",
    },
    Entry {
        code: E_IMPORT_ALIAS,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Alias on a non-design import",
        meaning: "`import \"<path>\" is not a design; only design imports take an alias`.",
        fix: "Remove `as <alias>`.",
    },
    Entry {
        code: E_RUNE_NAMESPACE_COLLISION,
        band: DOMAIN_BAND,
        severity: Severity::Error,
        title: "Rune namespace collides with a package",
        meaning: "`imported rune namespace '<n>' collides with the package declared by '<file>'` — an imported namespace becomes a package of its own.",
        fix: "Rename the `.mox` package.",
    },
    Entry {
        code: E_RUNE_FUNCTION_PARTIAL,
        band: DOMAIN_BAND,
        severity: Severity::Warning,
        title: "Rune function not fully lowered",
        meaning: "`function '<f>' lowers without a \"rune\" body: …`, or `function '<f>' declares no output and is skipped` — the rest of the import is unaffected.",
        fix: "Implement the function in the host, or simplify its body to the supported subset.",
    },
];
