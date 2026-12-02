//! Wire-format validation for serialized pherolang artifacts — the portable
//! test kit behind `pherolang artifact check`.
//!
//! Third-party backends consume [`phero_ir::Model`] / [`phero_ir::ActorModel`]
//! / [`phero_ir::ddd::DddModel`] / [`phero_ir::events::EventModel`]
//! / [`phero_ir::deploy::DeployModel`] / [`phero_ir::usecases::UseCaseModel`]
//! / [`phero_ir::graph::GraphModel`]
//! (or read the serialized artifact directly) and emit canonical instance
//! JSON. This module checks the *format* invariants of those documents
//! without needing the originating model:
//!
//! * the root shape matches a known artifact kind (IR artifact, standalone
//!   actor-policy artifact, DDD design artifact, event-contract artifact,
//!   deployment artifact, use-case artifact, decision-model artifact,
//!   case-management artifact, interaction-flow artifact, semantic graph
//!   artifact, Rune model artifact, or canonical instance),
//! * `formatVersion` is present and supported — a higher version is rejected
//!   with an error naming it, mirroring the readers' version gate
//!   ([`phero_ir::IrError::UnsupportedFormatVersion`]),
//! * keys on known objects are camelCase (snake_case spellings of known
//!   structural keys are called out with the correct spelling),
//! * instance documents are sane: `$id`s are well-formed (`<class>/<n>`)
//!   and unique, `$type` is present, and every `$ref` resolves within the
//!   document;
//! * a DDD design artifact satisfies the artifact-only DDD contract from
//!   [`phero_backend_ddd::check_contract`] (resolved companions, legal
//!   stereotype/flag combinations, aligned parallel lists, the fixed strict
//!   `semantics` block on every `value` design and none on an entity/dto,
//!   and the DTO boundary: `dtoShape` present only on a `dto` design, its
//!   name/direction/member payloads, and every `DddTypeRef::Dto` resolving
//!   to a declared boundary) — the one per-kind check that inspects the
//!   deserialized artifact, not only its JSON shape.
//!
//! The wire-format contract itself is normative in the `phero-ir` crate docs;
//! `docs/BACKENDS.md` is the backend-author guide.
//!
//! Classification is **shape-sniffing**, not self-declared: no artifact kind
//! except instances carries a root `$type` discriminator. The precedence is
//! documented on [`check`], and
//! `tests::classification_table_over_all_artifact_kinds` pins it for every
//! kind — including the two shapes an [`phero_ir::ifml::IfmlModel`] artifact
//! collides with (the empty form and the module-only form; see the table).

use serde_json::Value;

mod instances;
mod keys;
mod kinds;
mod legacy;

use instances::check_instance;
use kinds::{
    check_actor_model, check_cmmn_model, check_ddd_model, check_deploy_model, check_dmn_model,
    check_event_model, check_graph_model, check_ifml_model, check_ir_model, check_rune_model,
    check_usecase_model,
};

/// The instance `formatVersion` this tool reads
/// ([`phero_runtime::INSTANCE_FORMAT_VERSION`]).
pub const SUPPORTED_INSTANCE_FORMAT_VERSION: u32 = phero_runtime::INSTANCE_FORMAT_VERSION;

/// The artifact kinds a document can be classified as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    /// A domain IR artifact (`phero_ir::Model`): root carries `packages`.
    IrModel,
    /// A standalone actor-policy artifact (`phero_ir::ActorModel`): root
    /// carries `blocks` (omitted when empty).
    ActorModel,
    /// A standalone DDD design artifact (`phero_ir::ddd::DddModel`): root
    /// carries an `application` object or a `modules` array (both omitted
    /// when empty).
    DddModel,
    /// A standalone event-contract artifact
    /// (`phero_ir::events::EventModel`): root carries an `events`,
    /// `channels`, or `subscriptions` array (all omitted when empty).
    EventModel,
    /// A standalone deployment artifact (`phero_ir::deploy::DeployModel`):
    /// root carries an `applications`, `profiles`, or `deployments` array
    /// (all omitted when empty).
    DeployModel,
    /// A standalone use-case artifact
    /// (`phero_ir::usecases::UseCaseModel`): root carries a `useCases`
    /// array (omitted when empty).
    UseCaseModel,
    /// A standalone decision-model artifact
    /// (`phero_ir::dmn::DmnModel`): root carries a `decisions` array
    /// (omitted when empty).
    DmnModel,
    /// A standalone case-management artifact (`phero_ir::cmmn::CmmnModel`):
    /// root carries a `cases` array (omitted when empty).
    CmmnModel,
    /// A semantic graph artifact (`phero_ir::graph::GraphModel`): root carries
    /// a `nodes` array (omitted when empty). The graph also carries an
    /// `applications` array — the deployment artifact's lookalike key — so
    /// its rule runs **before** the deployment rule.
    GraphModel,
    /// A standalone interaction-flow artifact
    /// (`phero_ir::ifml::IfmlModel`): root carries a `views`, `domains`,
    /// `actions`, `commands`, or `imports` entry (all omitted when
    /// empty). The `modules` key alone is shape-ambiguous with the DDD
    /// design artifact — a module-only IFML model classifies as a
    /// DddModel, the documented limitation.
    IfmlModel,
    /// A Rune model artifact (`phero_ir::rune::RuneModel`, RN19): root
    /// carries a `builtins` or `files` array (both omitted when empty).
    RuneModel,
    /// A canonical instance document: root `$type` is `phero.instance`.
    Instance,
}

/// Validates one artifact document, returning its kind or every violation
/// found. `path` prefixes each error line (the file the document came from).
pub fn check_str(path: &str, text: &str) -> Result<ArtifactKind, Vec<String>> {
    match check(text) {
        Ok(kind) => Ok(kind),
        Err(errors) => Err(errors
            .into_iter()
            .map(|error| format!("{path}: {error}"))
            .collect()),
    }
}

/// Validates one artifact document without path prefixing.
///
/// Classification precedence — the first matching rule wins:
///
/// 0. **Legacy markers (0.2-era artifacts).** A root carrying the pre-rename
///    provenance key or declaring the pre-rename instance discriminator is
///    rejected with the legacy module's migration message before any shape
///    is considered — never a generic `formatVersion` mismatch and never
///    `unknown root $type`. This is the only rule that inspects the old
///    spellings.
/// 1. **`$type` (instances).** A root `$type` selects the instance path:
///    `phero.instance` validates as an [`ArtifactKind::Instance`]; any other
///    string is rejected (IR/actor/DDD/event artifacts carry no root
///    `$type`).
/// 2. **`packages` → IR artifact.** A [`phero_ir::Model`] always emits
///    `packages`, so that key claims the document for
///    [`ArtifactKind::IrModel`]. `pheroVersion` is provenance and appears on
///    several kinds (the DDD design artifact now stamps it too), so it is
///    deliberately **not** a classifier key.
/// 3. **`decisions` → decision-model artifact.** A `formatVersion`-bearing
///    root that carries that array validates as an
///    [`ArtifactKind::DmnModel`]. This check runs *before* the IFML shape:
///    a decision-model root commonly also carries a `views` array (DMN's
///    decision views), which the IFML rule would claim — but `decisions`
///    exists on no other artifact root, so a decision-shaped document must
///    classify as a DmnModel (the mirror image of the views-before-DDD
///    rule below). A root carrying a `builtins` or `files` array is claimed
///    at the same point as an [`ArtifactKind::RuneModel`]: both keys exist
///    on no other artifact root (a graph's `files` is per application).
/// 4. **`views`/`domains`/`actions`/`commands`/`imports` → interaction
///    flow.** A `formatVersion`-bearing root carrying any of those entries
///    validates as an [`ArtifactKind::IfmlModel`]. This check runs *before*
///    the DDD shape so an IFML model that also carries `modules` classifies
///    as an IfmlModel; the keys exist on no other artifact, and a
///    module-only IFML model falls through to rule 5 — the documented
///    shape collision.
/// 5. **`application`/`modules` → DDD design.** A `formatVersion`-bearing
///    root without `blocks` that carries an `application` object or a
///    `modules` array validates as a [`ArtifactKind::DddModel`]. This check
///    runs *before* the actor fallback: those keys exist on no other
///    artifact, so design-shaped documents must be reported as designs even
///    when malformed (the tightened-fallback regression).
/// 6. **`events`/`channels`/`subscriptions` → event contract.** A
///    `formatVersion`-bearing root that carries any of those arrays
///    validates as an [`ArtifactKind::EventModel`]. Like the DDD rule this
///    runs *before* the actor fallback (the keys exist on no other
///    artifact), and after the DDD rule only for documentation symmetry —
///    the key sets are disjoint, so rules 5 and 6 can never both match.
/// 7. **`nodes` → semantic graph artifact.** A `formatVersion`-bearing root
///    that carries a `nodes` array validates as an
///    [`ArtifactKind::GraphModel`]. This check runs **before** the
///    deployment rule because the graph also carries an `applications`
///    array: `nodes` exists on no other artifact root, so it claims the
///    document first (the classifier ordering is load-bearing, not
///    documentation symmetry).
/// 8. **`applications`/`profiles`/`deployments` → deployment artifact.** A
///    `formatVersion`-bearing root that carries any of those arrays
///    validates as an [`ArtifactKind::DeployModel`] — **unless** rule 7
///    already claimed it (a graph artifact's `applications` look-alike). The
///    keys are disjoint from every earlier rule (`application` on a DDD
///    design is a singular object, not these plural arrays), so the ordering
///    is documentation symmetry again.
/// 9. **`useCases` → use-case artifact.** A `formatVersion`-bearing root
///    that carries that array validates as an
///    [`ArtifactKind::UseCaseModel`]. The key exists on no other artifact,
///    so the ordering is documentation symmetry once more.
/// 10. **`cases` → case artifact.** A `formatVersion`-bearing root that
///     carries that array validates as an [`ArtifactKind::CmmnModel`] —
///     same disjointness, same symmetry.
/// 11. **`blocks` or exactly `{"formatVersion": N}` → actor artifact.** The
///     canonical block-less [`phero_ir::ActorModel`] is exactly the version
///     marker, and the marker alone can only be an ActorModel (a Model always
///     emits `packages`; a DddModel always carries the design keys), so the
///     minimal-empty document falls here.
/// 12. **Anything else** is rejected as `unrecognized artifact`.
///
/// Known limitations, same root cause: the minimal-empty artifact is exactly
/// `{"formatVersion":2}` for several kinds, and shape-sniffing cannot tell
/// them apart.
///
/// - [`phero_ir::events::EventModel`] is empty-form-collided: an empty event
///   artifact serializes as exactly `{"formatVersion":2}` and classifies as
///   an ActorModel via rule 11 (only a non-empty one reaches rule 6).
/// - [`phero_ir::deploy::DeployModel`] is empty-form-collided the same way
///   (rule 11; only a non-empty one reaches rule 8).
/// - [`phero_ir::usecases::UseCaseModel`] is empty-form-collided the same way
///   (rule 11; only a non-empty one reaches rule 9).
/// - [`phero_ir::dmn::DmnModel`] is empty-form-collided the same way (rule
///   11; only a non-empty one reaches rule 3).
/// - [`phero_ir::cmmn::CmmnModel`] is empty-form-collided the same way (rule
///   11; only a non-empty one reaches rule 10's `cases` check first).
/// - [`phero_ir::graph::GraphModel`] is the exception: its marker deliberately
///   stayed at 1, so the empty graph serializes as `{"formatVersion":1}`,
///   reaches the minimal-empty actor fallback (rule 11), and is rejected
///   there by the actor's now-2 version gate — a **version mismatch, never a
///   legacy artifact**. Only a non-empty graph (at least one node) is
///   recognized, via rule 7's `nodes` check.
/// - [`phero_ir::rune::RuneModel`] is empty-form-collided like the graph:
///   its marker is 1, so the empty Rune model reaches rule 11 and is
///   rejected by the actor's version gate. A compiled Rune model always
///   carries `builtins`, so only a hand-built empty one hits this.
/// - [`phero_ir::ifml::IfmlModel`] is empty-form-collided (rule 11; only a
///   non-empty one reaches rule 4) and module-only-collided: an IFML model
///   carrying *only* `modules` shape-matches the DDD design keys and
///   classifies as a DddModel (rule 5). Any other IFML key claims it.
///
/// A root `$type` discriminator on all artifact kinds would resolve both, at
/// the cost of a wire-format change (golden churn, version bump) — see the
/// classification table test for the pinned behavior.
pub fn check(text: &str) -> Result<ArtifactKind, Vec<String>> {
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => return Err(vec![format!("not valid JSON: {error}")]),
    };
    let Some(root) = value.as_object() else {
        return Err(vec!["artifact root must be a JSON object".to_string()]);
    };
    // Rule 0: a 0.2-era artifact is named as such before shape-sniffing.
    // The check must run first so neither the `$type` branch (a legacy
    // instance would otherwise become `unknown root $type`) nor the
    // `packages` branch (a legacy IR artifact would otherwise report a
    // `formatVersion` mismatch) can claim it.
    if let Some(message) = legacy::detect(root) {
        return Err(vec![message.to_string()]);
    }
    if let Some(tag) = root.get("$type") {
        return match tag.as_str() {
            Some(t) if t == phero_runtime::INSTANCE_TYPE => check_instance(root),
            Some(other) => Err(vec![format!(
                "unknown root $type {other:?}: instance documents declare $type {:?}; \
                 IR and actor artifacts carry no root $type",
                phero_runtime::INSTANCE_TYPE
            )]),
            None => Err(vec![format!("root $type must be a string, found {tag}")]),
        };
    }
    if root.contains_key("packages") {
        return check_ir_model(root);
    }
    // A decision-model artifact carries a `decisions` array — a key no
    // other artifact root has — so its check runs before the IFML shape: a
    // decision-model root commonly also carries a `views` array (DMN's
    // decision views), which the IFML rule below would claim. The empty
    // decision artifact serializes as exactly `{"formatVersion":2}` and
    // falls through to the actor fallback like the other empty forms.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && root.get("decisions").is_some_and(Value::is_array)
    {
        return check_dmn_model(root);
    }
    // A Rune model artifact carries `builtins` (every compile references
    // the built-in library) and `files` — root keys no other artifact has.
    // The empty Rune model is exactly `{"formatVersion":1}` and falls
    // through to the actor fallback like the other empty forms.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && (root.get("builtins").is_some_and(Value::is_array)
            || root.get("files").is_some_and(Value::is_array))
    {
        return check_rune_model(root);
    }
    // An IFML interaction-flow artifact carries a `views`, `domains`,
    // `actions`, `commands`, or `imports` entry — keys no other artifact
    // has — so its check runs before the DDD shape: an IFML model that
    // also carries `modules` must classify as an IfmlModel, never the
    // DddModel design shape. A module-only IFML model (no other IFML key)
    // falls through to the DDD rule — the documented shape collision,
    // shared root cause with the empty-form limitation below.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && (root.get("views").is_some_and(Value::is_array)
            || root.get("domains").is_some_and(Value::is_array)
            || root.get("actions").is_some_and(Value::is_array)
            || root.get("commands").is_some_and(Value::is_array)
            || root.get("imports").is_some_and(Value::is_array))
    {
        return check_ifml_model(root);
    }
    // A DDD design artifact carries an `application` object or a `modules`
    // array — keys no other artifact has — so its check runs before the
    // actor fallback: anything with the design shape must validate as a
    // DddModel, never as a (block-less) ActorModel.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && !root.contains_key("blocks")
        && (root.get("application").is_some_and(Value::is_object)
            || root.get("modules").is_some_and(Value::is_array))
    {
        return check_ddd_model(root);
    }
    // An event-contract artifact carries an `events`, `channels`, or
    // `subscriptions` array — keys no other artifact has — so its check
    // runs before the actor fallback: anything with the event shape must
    // validate as an EventModel, never as a (block-less) ActorModel. The
    // empty event artifact serializes as exactly `{"formatVersion":2}` and
    // therefore falls through to the actor fallback (the documented
    // empty-form limitation, shared with IFML and deployments).
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && (root.get("events").is_some_and(Value::is_array)
            || root.get("channels").is_some_and(Value::is_array)
            || root.get("subscriptions").is_some_and(Value::is_array))
    {
        return check_event_model(root);
    }
    // A semantic-graph artifact carries a `nodes` array — a key no other
    // artifact root has — so its check runs **before** the deployment rule:
    // the graph also carries an `applications` array, which is the
    // deployment artifact's lookalike key, and the graph rule must claim the
    // document first. The empty graph serializes as exactly
    // `{"formatVersion":2}` and falls through to the actor fallback like the
    // other empty forms.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && root.get("nodes").is_some_and(Value::is_array)
    {
        return check_graph_model(root);
    }
    // A deployment artifact carries an `applications`, `profiles`, or
    // `deployments` array — keys no other artifact has (`application` on a
    // DDD design is a singular *object*, not these plural arrays) — so its
    // check runs before the actor fallback. The empty deployment artifact
    // serializes as exactly `{"formatVersion":2}` and falls through to the
    // actor fallback like the event/IFML empty forms.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && (root.get("applications").is_some_and(Value::is_array)
            || root.get("profiles").is_some_and(Value::is_array)
            || root.get("deployments").is_some_and(Value::is_array))
    {
        return check_deploy_model(root);
    }
    // A use-case artifact carries a `useCases` array — a key no other
    // artifact has — so its check runs before the actor fallback. The empty
    // use-case artifact serializes as exactly `{"formatVersion":2}` and
    // falls through to the actor fallback like the event/deployment/IFML
    // empty forms.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && root.get("useCases").is_some_and(Value::is_array)
    {
        return check_usecase_model(root);
    }
    // A case artifact carries a `cases` array — likewise a key no other
    // artifact has. The empty case artifact serializes as exactly
    // `{"formatVersion":2}` and falls through to the actor fallback like
    // the other empty forms.
    if root.get("formatVersion").is_some_and(Value::is_u64)
        && root.get("cases").is_some_and(Value::is_array)
    {
        return check_cmmn_model(root);
    }
    // No `packages`, no decision-model shape, no IFML shape,
    // no DDD design shape, no
    // event-contract shape, no deployment shape, no use-case shape: the
    // canonical block-less ActorModel is exactly `{"formatVersion": N}` —
    // a Model always emits `packages`, a DddModel always carries the
    // design keys, an EventModel always carries one of the event arrays, a
    // DeployModel always carries one of the deployment arrays, a
    // UseCaseModel always carries `useCases`, a DmnModel always
    // carries `decisions`, an IfmlModel always carries one of the IFML
    // keys. Anything else has no known root shape.
    if root.contains_key("blocks") || (root.len() == 1 && root.contains_key("formatVersion")) {
        return check_actor_model(root);
    }
    Err(vec![format!(
        "unrecognized artifact: no known root shape (IR artifacts carry \"packages\", \
         actor artifacts \"blocks\", interaction-flow artifacts \
         \"views\"/\"domains\"/\"actions\"/\"commands\", \
         DDD design artifacts \"application\"/\"modules\", \
         event artifacts \"events\"/\"channels\"/\"subscriptions\", \
         deployment artifacts \"applications\"/\"profiles\"/\"deployments\", \
         semantic graph artifacts \"nodes\", \
         use-case artifacts \"useCases\", \
         decision artifacts \"decisions\", \
         Rune model artifacts \"builtins\"/\"files\", \
         instances declare $type {:?})",
        phero_runtime::INSTANCE_TYPE
    )])
}

#[cfg(test)]
mod tests;
