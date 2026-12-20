//! Golden-artifact conformance test: compiling the canonical `.ddd` design
//! against its imported domain model must produce a [`DddModel`] whose
//! pretty JSON byte-matches the committed golden artifact, and the artifact
//! must round-trip through `from_json`.
//!
//! Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-driver
//! --test ddd_golden`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use phero_driver::compile_ddd_str;

fn workspace_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../")
            .canonicalize()
            .expect("workspace root")
    })
}

fn fixture_path(relative: &str) -> PathBuf {
    workspace_root().join(relative)
}

const DESIGN_PATH: &str = "tests/conformance/ddd/library.ddd";
const DOMAIN_PATH: &str = "tests/conformance/ddd/library.mox";
const ARTIFACT_PATH: &str = "tests/conformance/ddd/library.ddd.json";

/// The pherolang#176/#180 fixture: a multi-machine module exercising the
/// transition bindings and the scoped guards; its golden carries the
/// `transition` and `conditionPaths` wire fields.
const TIMESHEET_DESIGN_PATH: &str = "tests/conformance/ddd/timesheet.ddd";
const TIMESHEET_DOMAIN_PATH: &str = "tests/conformance/ddd/timesheet.mox";
const TIMESHEET_ARTIFACT_PATH: &str = "tests/conformance/ddd/timesheet.ddd.json";

/// The pherolang#179 fixture: module-level `children PayRun` child operations
/// over the aggregate's contained collection/scalar children; its golden
/// carries `childOperations` and each operation's `childScope`.
const CHILDOPS_DESIGN_PATH: &str = "tests/conformance/ddd/childops.ddd";
const CHILDOPS_DOMAIN_PATH: &str = "tests/conformance/ddd/childops.mox";
const CHILDOPS_ARTIFACT_PATH: &str = "tests/conformance/ddd/childops.ddd.json";

/// The pherolang#178 fixture: executable service/repository statement bodies
/// (`let`/let-else, guard, assignment, reductions, `if`/`else`, `return`)
/// alongside `capability`/`when` clauses; its golden carries the `bodies`
/// `"stmt"` targets and each service body's `bodyReceiver`.
const BODIES_DESIGN_PATH: &str = "tests/conformance/ddd/bodies.ddd";
const BODIES_DOMAIN_PATH: &str = "tests/conformance/ddd/bodies.mox";
const BODIES_ARTIFACT_PATH: &str = "tests/conformance/ddd/bodies.ddd.json";

/// The DD2 value-semantics fixture (issue pherolang#299): three value
/// designs — enum/datatype fields, a nested value (a value containing
/// values), and a `nonPersistent` one; the golden carries the fixed
/// `semantics` block on each.
const VALUES_DESIGN_PATH: &str = "tests/conformance/ddd/values.ddd";
const VALUES_DOMAIN_PATH: &str = "tests/conformance/ddd/values.mox";
const VALUES_ARTIFACT_PATH: &str = "tests/conformance/ddd/values.ddd.json";

/// The DD3 DTO-boundary fixture (issue pherolang#300): the mirror,
/// projection (select, rename, derive), and standalone forms, a nested DTO
/// member, and DTOs filling a service operation's parameter and return
/// slots; the golden carries each `dtoShape` and the `DddTypeRef` DTO
/// references.
const DTOS_DESIGN_PATH: &str = "tests/conformance/ddd/dtos.ddd";
const DTOS_DOMAIN_PATH: &str = "tests/conformance/ddd/dtos.mox";
const DTOS_ARTIFACT_PATH: &str = "tests/conformance/ddd/dtos.ddd.json";

/// The DD7 declared-error fixture (issue pherolang#304): an application
/// error with a typed payload, a module-private one, a DTO payload, the
/// prelude, a body raising a declared error, a stated domain `op` call, and
/// a delegation whose `throws` is a superset of its target's; the golden
/// carries `errors` at both scopes and the resolved `throws` references.
const ERRORS_DESIGN_PATH: &str = "tests/conformance/ddd/errors.ddd";
const ERRORS_DOMAIN_PATH: &str = "tests/conformance/ddd/errors.mox";
const ERRORS_ARTIFACT_PATH: &str = "tests/conformance/ddd/errors.ddd.json";

/// Compiles one `(design, domain)` fixture pair the way the CLI resolves
/// the import (paths relative to the design file) and returns the lowered
/// artifact, failing on any diagnostic.
fn compile_fixture(design_path: &str, domain_path: &str) -> phero_ir::ddd::DddModel {
    let design_absolute = fixture_path(design_path);
    let source = std::fs::read_to_string(&design_absolute)
        .unwrap_or_else(|error| panic!("read conformance design {design_path}: {error}"));
    let domain_absolute = fixture_path(domain_path);
    let domain = std::fs::read_to_string(&domain_absolute)
        .unwrap_or_else(|error| panic!("read conformance domain {domain_path}: {error}"));

    // The driver is filesystem-free: the harness resolves the import the
    // way the CLI does (relative to the design file) and provides the
    // domain text under its resolved absolute path.
    let compilation = compile_ddd_str(
        design_absolute.to_str().expect("utf-8 path"),
        &source,
        &phero_driver::CompileInputs::from_domains(&[(
            domain_absolute.to_str().expect("utf-8 path").to_string(),
            domain,
        )]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "conformance design must compile clean: {:?}",
        compilation.diagnostics
    );
    let model = compilation.model.expect("design artifact lowered");
    assert_eq!(
        model.format_version,
        phero_ir::ddd::DDD_MODEL_FORMAT_VERSION
    );
    model
}

/// Byte-compiles the lowered artifact against the committed golden (or
/// rewrites it under `PHERO_UPDATE_FIXTURES=1`).
fn assert_golden_artifact(model: phero_ir::ddd::DddModel, artifact_path: &str, design_path: &str) {
    let json = model.to_json_pretty().expect("serialize IR");

    let artifact = fixture_path(artifact_path);
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        // Atomic: `golden_artifact_round_trips_through_from_json` reads this
        // golden concurrently (pherolang#455).
        phero_testkit::write_golden_atomic(&artifact, &json);
        eprintln!("updated {}", artifact.display());
        return;
    }
    let expected = std::fs::read_to_string(&artifact).unwrap_or_else(|_| {
        panic!(
            "missing golden artifact {}; regenerate with PHERO_UPDATE_FIXTURES=1",
            artifact.display()
        )
    });
    assert_eq!(
        json, expected,
        "DDD artifact for {design_path} drifted from the golden file"
    );
}

#[test]
fn conformance_design_matches_golden_artifact() {
    let model = compile_fixture(DESIGN_PATH, DOMAIN_PATH);
    assert_eq!(
        model
            .application
            .as_ref()
            .map(|application| application.name.as_str()),
        Some("Library")
    );
    assert_eq!(
        model
            .modules
            .iter()
            .map(|module| module.name.as_str())
            .collect::<Vec<_>>(),
        ["media", "person"]
    );

    assert_golden_artifact(model, ARTIFACT_PATH, DESIGN_PATH);
}

#[test]
fn conformance_timesheet_matches_golden_artifact() {
    let model = compile_timesheet_with_events();
    // The pherolang#176/#180 wire fields carry the fixture's bindings.
    let submit = &model.modules[0].services[0].operations[0];
    let transition = submit.transition.as_ref().expect("the transition binding");
    assert_eq!(transition.trigger, "Submit");
    assert_eq!(transition.machine.as_deref(), Some("PayRunStatus"));
    assert_eq!(submit.condition_paths.len(), 2);
    // The epic pherolang#381 producer-lowering inputs: the resolved contract,
    // the owning arm, the explicit and implicit payload bindings, and the
    // fixed outbox block — the one spec a downstream producer consumes.
    let approve = &model.modules[0].services[0].operations[1];
    assert_eq!(
        approve.emission,
        Some(phero_ir::ddd::EmissionContract::outbox())
    );
    let posted = &approve.emitted_refs[0];
    assert_eq!(posted.contract.as_deref(), Some(TIMESHEET_EVENTS_KEY));
    assert_eq!(
        posted.arm.as_ref().map(|arm| arm.trigger.as_str()),
        Some("Approve")
    );
    assert_eq!(posted.payload.len(), 2);
    let reverse = &model.modules[0].services[0].operations[2].emitted_refs[0];
    assert_eq!(
        reverse
            .payload
            .iter()
            .map(|binding| binding.source)
            .collect::<Vec<_>>(),
        [
            phero_ir::ddd::BindingSource::Explicit,
            phero_ir::ddd::BindingSource::Implicit
        ]
    );
    assert_golden_artifact(model, TIMESHEET_ARTIFACT_PATH, TIMESHEET_DESIGN_PATH);
}

/// The `.evt` contract's provided identity: the import as written, so the
/// golden's `contract` stays machine-independent.
const TIMESHEET_EVENTS_KEY: &str = "timesheet.evt";

/// The timesheet design compiled with its `.evt` contract (epic
/// pherolang#381) — the host's events bucket, keyed by the import as
/// written.
fn compile_timesheet_with_events() -> phero_ir::ddd::DddModel {
    compile_with_events(
        TIMESHEET_DESIGN_PATH,
        TIMESHEET_DOMAIN_PATH,
        "tests/conformance/ddd/timesheet.evt",
        TIMESHEET_EVENTS_KEY,
    )
}

/// A design compiled with its one `.evt` contract, provided under `key`
/// (the import as written).
fn compile_with_events(
    design_path: &str,
    domain_path: &str,
    events_path: &str,
    key: &str,
) -> phero_ir::ddd::DddModel {
    let domain_absolute = fixture_path(domain_path);
    let domain = std::fs::read_to_string(&domain_absolute).expect("read the domain");
    let domain_key = domain_absolute.to_str().expect("utf-8 path").to_string();
    let events_source =
        std::fs::read_to_string(fixture_path(events_path)).expect("read the events");
    let evt = phero_driver::compile_evt_str(
        fixture_path(events_path).to_str().expect("utf-8 path"),
        &events_source,
        &phero_driver::CompileInputs::from_domains(&[(domain_key.clone(), domain.clone())]),
    );
    let events = evt
        .model
        .unwrap_or_else(|| panic!("{events_path} must compile: {:?}", evt.diagnostics));
    let design_absolute = fixture_path(design_path);
    let source = std::fs::read_to_string(&design_absolute).expect("read the design");
    let compilation = compile_ddd_str(
        design_absolute.to_str().expect("utf-8 path"),
        &source,
        &phero_driver::CompileInputs::from_domains(&[(domain_key, domain)])
            .with_events(vec![(key.to_string(), events)]),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "conformance design must compile clean: {:?}",
        compilation.diagnostics
    );
    compilation.model.expect("design artifact lowered")
}

/// The pherolang#179 child-operation fixture: the `children PayRun` blocks lower
/// onto the root's design as `childOperations`, each naming the child
/// feature and its resolved class (one carrying a capability and a
/// root-scoped guard, pherolang#528); ordinary service operations stay
/// untouched.
#[test]
fn conformance_childops_matches_golden_artifact() {
    let model = compile_fixture(CHILDOPS_DESIGN_PATH, CHILDOPS_DOMAIN_PATH);
    let design = model.modules[0]
        .designs
        .iter()
        .find(|design| design.class.as_deref() == Some("PayRun"))
        .expect("the PayRun design");
    assert_eq!(
        design
            .child_operations
            .iter()
            .map(|operation| operation.name.as_str())
            .collect::<Vec<_>>(),
        [
            "addLine",
            "removeLine",
            "recalculateLine",
            "guardedLine",
            "describeLine",
            "annotate"
        ],
    );
    assert_eq!(
        design.child_operations[0]
            .child_scope
            .as_ref()
            .map(|scope| (scope.feature.as_str(), scope.class.as_str())),
        Some(("lines", "nz.example.payroll.PayRunLine")),
    );
    // pherolang#528: the capability-gated child operation reads the root's
    // state through `root.` and lowers one root-scoped condition path.
    let guarded = &design.child_operations[3];
    assert_eq!(guarded.capabilities, ["RecordPayRunLines"]);
    assert_eq!(
        guarded
            .condition_paths
            .iter()
            .map(|path| (&path.scope, path.field.as_str()))
            .collect::<Vec<_>>(),
        [(
            &phero_ir::ddd::ConditionScope::Root {
                class: "nz.example.payroll.PayRun".to_string()
            },
            "status"
        )],
    );
    assert_golden_artifact(model, CHILDOPS_ARTIFACT_PATH, CHILDOPS_DESIGN_PATH);
}

/// The pherolang#178 body fixture: every service body records its primary
/// repository (`bodyReceiver`) and lowers a `"stmt"` body target; the
/// repository operation's body carries no receiver.
#[test]
fn conformance_bodies_matches_golden_artifact() {
    let model = compile_fixture(BODIES_DESIGN_PATH, BODIES_DOMAIN_PATH);
    let service = &model.modules[0].services[0];
    let submit = service
        .operations
        .iter()
        .find(|operation| operation.name == "submit")
        .expect("the submit body operation");
    assert_eq!(submit.body_receiver.as_deref(), Some("PayRunRepository"));
    assert!(submit.bodies.contains_key("stmt"));
    let approve = service
        .operations
        .iter()
        .find(|operation| operation.name == "approve")
        .expect("the approve body operation");
    assert_eq!(approve.condition.as_deref(), Some("status == Draft"));
    assert_eq!(approve.capabilities, ["ApprovePayRun"]);
    assert_eq!(approve.body_receiver.as_deref(), Some("PayRunRepository"));

    let run = model.modules[0]
        .designs
        .iter()
        .find(|design| design.class.as_deref() == Some("PayRun"))
        .expect("the PayRun design");
    let total = run
        .repository
        .as_ref()
        .and_then(|repository| {
            repository
                .operations
                .iter()
                .find(|operation| operation.name == "totalQuantity")
        })
        .expect("the repository body operation");
    assert!(total.bodies.contains_key("stmt"));

    assert_golden_artifact(model, BODIES_ARTIFACT_PATH, BODIES_DESIGN_PATH);
}

/// The DD7 error-vocabulary fixture: both scopes lower their declarations,
/// the resolution carries application/module/prelude scopes, and the
/// delegation copies the target's set as a superset.
#[test]
fn conformance_errors_matches_golden_artifact() {
    let model = compile_fixture(ERRORS_DESIGN_PATH, ERRORS_DOMAIN_PATH);
    assert_eq!(
        model
            .errors
            .iter()
            .map(|error| error.name.as_str())
            .collect::<Vec<_>>(),
        ["PaymentDeclined", "OutOfStock"]
    );
    assert_eq!(
        model.errors[0].description.as_deref(),
        Some("The payment was refused by the provider.")
    );
    assert_eq!(
        model.modules[0]
            .errors
            .iter()
            .map(|error| error.name.as_str())
            .collect::<Vec<_>>(),
        ["InvoiceAlreadyIssued", "DeclinedDetail"]
    );
    assert_eq!(
        model.modules[0].errors[0].description.as_deref(),
        Some("The invoice for this order was already issued.")
    );
    assert!(matches!(
        model.modules[0].errors[1].fields[0].type_,
        phero_ir::ddd::DddTypeRef::Dto { .. }
    ));
    let pay = &model.modules[0].services[0].operations[0];
    assert_eq!(
        pay.throws
            .iter()
            .map(|reference| (reference.name.as_str(), reference.scope))
            .collect::<Vec<_>>(),
        [
            ("PaymentDeclined", phero_ir::ddd::ErrorScope::Application),
            ("OutOfStock", phero_ir::ddd::ErrorScope::Application),
            ("NotFound", phero_ir::ddd::ErrorScope::Prelude),
            ("InvoiceAlreadyIssued", phero_ir::ddd::ErrorScope::Module),
        ]
    );
    assert_golden_artifact(model, ERRORS_ARTIFACT_PATH, ERRORS_DESIGN_PATH);
}

/// The DD2 value fixture (issue pherolang#299): every value design carries
/// the fixed strict semantics block, and none of the three names an
/// identity, a contained entity, or an entity reference.
#[test]
fn conformance_values_matches_golden_artifact() {
    let model = compile_fixture(VALUES_DESIGN_PATH, VALUES_DOMAIN_PATH);
    assert_eq!(
        model.modules[0]
            .designs
            .iter()
            .map(|design| design.class.as_deref().unwrap_or_default())
            .collect::<Vec<_>>(),
        ["Money", "PriceRange", "Snapshot"],
    );
    for design in &model.modules[0].designs {
        assert_eq!(
            design.semantics.as_ref(),
            Some(&phero_ir::ddd::ValueSemantics::strict()),
            "value design '{}' carries the fixed block",
            design.class.as_deref().unwrap_or_default()
        );
    }
    assert!(model.modules[0].designs[2].flags.non_persistent);
    assert_golden_artifact(model, VALUES_ARTIFACT_PATH, VALUES_DESIGN_PATH);
}

/// The DD3 DTO fixture (issue pherolang#300): the mirror copies the source
/// class's stored features, the projection selects/renames/derives in
/// declaration order (and is therefore output-only), the standalone
/// boundary declares its members — one of them a nested DTO — and the
/// service operation's parameter and return slots carry the DTO references.
#[test]
fn conformance_dtos_matches_golden_artifact() {
    use phero_ir::ddd::{DddTypeRef, DtoDirection, DtoMemberKind};

    let model = compile_fixture(DTOS_DESIGN_PATH, DTOS_DOMAIN_PATH);
    let designs = &model.modules[0].designs;
    let shape = |name: &str| {
        designs
            .iter()
            .filter_map(|design| design.dto_shape.as_ref())
            .find(|shape| shape.name == name)
            .unwrap_or_else(|| panic!("expected the dto shape '{name}'"))
    };
    let member_names = |name: &str| -> Vec<&str> {
        shape(name)
            .members
            .iter()
            .map(|member| member.name.as_str())
            .collect()
    };

    // Mirror: every stored feature of the source class, in declaration
    // order; `Author` has no entity design, so the mirror is its only design.
    assert_eq!(member_names("Author"), ["name", "handle"]);
    assert_eq!(shape("Author").direction, DtoDirection::Input);

    // Projection: selections, a renamed plain path, and a derivation.
    assert_eq!(
        member_names("BookSummary"),
        ["isbn", "title", "currency", "code", "pricey", "authorName"],
    );
    assert_eq!(shape("BookSummary").direction, DtoDirection::Output);
    let summary = shape("BookSummary");
    assert_eq!(summary.members[4].kind, DtoMemberKind::Derive);
    assert_eq!(
        summary.members[4].expression.as_deref(),
        Some("priceCents > 5000")
    );
    assert_eq!(summary.members[5].kind, DtoMemberKind::Select);
    assert_eq!(summary.members[5].path, ["author", "name"]);

    // Standalone: declared members, one of them another DTO boundary.
    let request = shape("OrderRequest");
    assert_eq!(request.direction, DtoDirection::Input);
    assert_eq!(member_names("OrderRequest"), ["book", "currency", "codes"]);
    assert_eq!(request.members[0].kind, DtoMemberKind::Declared);
    assert_eq!(
        request.members[0].type_,
        DddTypeRef::dto("BookDraft"),
        "a nested DTO member keeps its boundary reference"
    );

    // Service slots: a DTO return and a DTO parameter.
    let operations = &model.modules[0].services[0].operations;
    assert_eq!(
        operations[0].return_type,
        Some(DddTypeRef::dto("BookDraft"))
    );
    assert_eq!(
        operations[1].return_type,
        Some(DddTypeRef::dto("BookSummary"))
    );
    assert_eq!(
        operations[2].params[0].type_,
        DddTypeRef::dto("OrderRequest")
    );

    assert_golden_artifact(model, DTOS_ARTIFACT_PATH, DTOS_DESIGN_PATH);
}

#[test]
fn golden_artifact_round_trips_through_from_json() {
    let expected = std::fs::read_to_string(fixture_path(ARTIFACT_PATH))
        .unwrap_or_else(|error| panic!("read golden artifact {ARTIFACT_PATH}: {error}"));
    let model =
        phero_ir::ddd::DddModel::from_json(&expected).expect("golden artifact must deserialize");
    assert_eq!(
        model.format_version,
        phero_ir::ddd::DDD_MODEL_FORMAT_VERSION
    );
    let reserialized = model.to_json_pretty().expect("re-serialize IR");
    assert_eq!(reserialized, expected, "artifact round trip must be stable");
}

/// The DD4 + DD5 fixture (issues pherolang#301/#302): an authored `root`,
/// an authored `aggregate <Root>` restatement, an aggregate invariant over
/// collection algebra, and a value invariant.
const AGGREGATES_DESIGN_PATH: &str = "tests/conformance/ddd/aggregates.ddd";
const AGGREGATES_DOMAIN_PATH: &str = "tests/conformance/ddd/aggregates.mox";
const AGGREGATES_ARTIFACT_PATH: &str = "tests/conformance/ddd/aggregates.ddd.json";

#[test]
fn aggregates_and_invariants_fixture_matches_its_golden() {
    let model = compile_fixture(AGGREGATES_DESIGN_PATH, AGGREGATES_DOMAIN_PATH);
    let order = &model.modules[0].designs[0];
    assert_eq!(order.is_aggregate_root, Some(true));
    assert_eq!(order.invariants.len(), 2);
    let line = &model.modules[0].designs[1];
    assert_eq!(line.is_aggregate_root, Some(false));
    assert_eq!(
        line.aggregate.as_ref().expect("membership").origin,
        phero_ir::ddd::AggregateOrigin::Authored
    );
    assert_golden_artifact(model, AGGREGATES_ARTIFACT_PATH, AGGREGATES_DESIGN_PATH);
}

// --- DD8: a fragmented application (issue pherolang#305) ---------------------

/// The root of the fragmented fixture: an application with `sales` and
/// `billing` fragments, where `billing` reopens the root's `core` module and
/// resolves its own domain import from its own directory.
const APP_ROOT_PATH: &str = "tests/conformance/ddd/app/app.ddd";
/// The fixture's fragments, in the root's import order.
const APP_FRAGMENT_PATHS: [&str; 2] = [
    "tests/conformance/ddd/app/sales.ddd",
    "tests/conformance/ddd/app/billing.ddd",
];
/// The domain the root and the billing fragment import.
const APP_DOMAIN_PATH: &str = "tests/conformance/ddd/app/app.mox";
/// The one merged artifact the application lowers to.
const APP_ARTIFACT_PATH: &str = "tests/conformance/ddd/app/app.ddd.json";

#[test]
fn a_fragmented_application_matches_one_merged_golden_artifact() {
    let root_absolute = fixture_path(APP_ROOT_PATH);
    let root = std::fs::read_to_string(&root_absolute).expect("read the fixture root");
    let fragments: Vec<phero_driver::DddFragment> = APP_FRAGMENT_PATHS
        .iter()
        .map(|relative| {
            let absolute = fixture_path(relative);
            phero_driver::DddFragment {
                path: absolute.display().to_string(),
                source: std::fs::read_to_string(&absolute).expect("read a fixture fragment"),
            }
        })
        .collect();
    let domain_absolute = fixture_path(APP_DOMAIN_PATH);
    let domains = [(
        domain_absolute.display().to_string(),
        std::fs::read_to_string(&domain_absolute).expect("read the fixture domain"),
    )];
    let compilation = phero_driver::compile_ddd_app_str(
        root_absolute.to_str().expect("utf-8 path"),
        &root,
        &fragments,
        &phero_driver::CompileInputs::from_domains(&domains),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "the fragmented fixture must compile clean: {:?}",
        compilation.diagnostics
    );
    let model = compilation.model.expect("one merged design artifact");
    // `core` reopened across the root and the billing fragment: one module,
    // members in import order.
    let core = model
        .modules
        .iter()
        .find(|module| module.name == "core")
        .expect("the root's core module");
    let designs: Vec<&str> = core
        .designs
        .iter()
        .filter_map(|design| design.class.as_deref())
        .collect();
    assert_eq!(
        designs,
        ["Order", "Invoice"],
        "core reopens in import order"
    );
    assert_eq!(core.services.len(), 1);
    assert!(
        model.modules.iter().any(|module| module.name == "sales"),
        "the sales fragment contributes its module"
    );
    assert_golden_artifact(model, APP_ARTIFACT_PATH, APP_ROOT_PATH);
}

// --- DD9: typed repository queries (issue pherolang#306) ---------------------

/// The query fixture: a many-valued finder, a single-result `[0..1]` finder,
/// a DTO-projection return, a capability-gated finder, and a cursor one. Its
/// golden carries each operation's `query` block (verbatim predicate,
/// resolved sort field types, pagination, `readOnly`) and the resolved
/// capability references.
const QUERIES_DESIGN_PATH: &str = "tests/conformance/ddd/queries.ddd";
const QUERIES_DOMAIN_PATH: &str = "tests/conformance/ddd/queries.mox";
const QUERIES_ARTIFACT_PATH: &str = "tests/conformance/ddd/queries.ddd.json";

#[test]
fn conformance_queries_matches_golden_artifact() {
    let model = compile_fixture(QUERIES_DESIGN_PATH, QUERIES_DOMAIN_PATH);
    let repository = model.modules[0].designs[0]
        .repository
        .as_ref()
        .expect("the fixture designs a repository");
    let query = repository
        .operations
        .iter()
        .find(|operation| operation.name == "openFor")
        .and_then(|operation| operation.query.as_ref())
        .expect("the finder lowers its query");
    assert!(query.read_only);
    assert_eq!(query.sort.len(), 2);
    assert_eq!(query.sort[0].field, "createdDate");
    assert_golden_artifact(model, QUERIES_ARTIFACT_PATH, QUERIES_DESIGN_PATH);
}

// --- the persistence lifecycle (pherolang#371) ---------------------------------

const LIFECYCLE_DESIGN_PATH: &str = "tests/conformance/ddd/lifecycle.ddd";
const LIFECYCLE_DOMAIN_PATH: &str = "tests/conformance/ddd/lifecycle.mox";
const LIFECYCLE_ARTIFACT_PATH: &str = "tests/conformance/ddd/lifecycle.ddd.json";

#[test]
fn conformance_lifecycle_matches_golden_artifact() {
    use phero_ir::ddd::{DeletedVisibility, DeletionPropagation, DeletionStrategy};
    let model = compile_fixture(LIFECYCLE_DESIGN_PATH, LIFECYCLE_DOMAIN_PATH);
    let designs = &model.modules[0].designs;
    let order = designs[0].lifecycle.as_ref().expect("Order lifecycle");
    assert_eq!(order.deletion, DeletionStrategy::Soft);
    assert_eq!(order.visibility, Some(DeletedVisibility::ExcludeByDefault));
    assert_eq!(order.propagation, DeletionPropagation::Restrict);
    let session = designs[2].lifecycle.as_ref().expect("Session lifecycle");
    assert_eq!(session.deletion, DeletionStrategy::Hard);
    assert!(session.marker.is_none() && session.visibility.is_none());
    assert_golden_artifact(model, LIFECYCLE_ARTIFACT_PATH, LIFECYCLE_DESIGN_PATH);
}

const COMPOSITES_DESIGN_PATH: &str = "tests/conformance/ddd/composites.ddd";
const COMPOSITES_DOMAIN_PATH: &str = "tests/conformance/ddd/composites.mox";
const COMPOSITES_ARTIFACT_PATH: &str = "tests/conformance/ddd/composites.ddd.json";

/// The pherolang#525 composite fixture: a two-step composite whose second
/// step binds the first step's record implicitly, a three-step composite
/// mixing implicit bindings with an explicit one (the explicit binding
/// names the class two members share, so the other stays request input),
/// and `emits` on a composite with a payload bound from the steps' records.
/// The steps span two modules of one application.
#[test]
fn conformance_composites_matches_golden_artifact() {
    use phero_ir::ddd::StepBinding;

    let model = compile_with_events(
        COMPOSITES_DESIGN_PATH,
        COMPOSITES_DOMAIN_PATH,
        "tests/conformance/ddd/composites.evt",
        "composites.evt",
    );
    let onboarding = model
        .modules
        .iter()
        .flat_map(|module| module.services.iter())
        .find(|service| service.name == "OnboardingService")
        .expect("the onboarding service");
    let hire = &onboarding.operations[0];
    let names: Vec<(&str, &str)> = hire
        .steps
        .iter()
        .map(|step| (step.service.as_str(), step.operation.as_str()))
        .collect();
    assert_eq!(
        names,
        [("PersonService", "enrol"), ("WorkerService", "register")]
    );
    assert!(hire.steps[0].bindings.is_empty());
    assert_eq!(hire.steps[1].bindings, [StepBinding::new("person", 0)]);
    assert!(hire.steps.iter().all(|step| step.service_ref.is_some()));
    assert!(hire.delegation.is_none() && hire.params.is_empty());
    assert_eq!(hire.emitted_refs[0].payload.len(), 2);
    assert_eq!(
        hire.emitted_refs[0].contract.as_deref(),
        Some("composites.evt")
    );
    let onboard = &onboarding.operations[1];
    assert_eq!(onboard.steps[1].bindings, [StepBinding::new("person", 0)]);
    assert_eq!(
        onboard.steps[2].bindings,
        [
            StepBinding::new("worker", 1),
            StepBinding::new("manager", 0)
        ]
    );
    assert_golden_artifact(model, COMPOSITES_ARTIFACT_PATH, COMPOSITES_DESIGN_PATH);
}
