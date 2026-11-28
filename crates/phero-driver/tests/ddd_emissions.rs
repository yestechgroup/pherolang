//! Integration tests for executable emissions (epic pherolang#381): the
//! arm-scoped `emits <Event> on <Trigger>` binding (EV2, E0409/E0410), the
//! payload bindings typed against the provided `.evt` contract (E0411–
//! E0414, the implicit same-name completion, the bucket-less explicit-only
//! posture), the protected-surface warning (E0415), duplicate emissions
//! (E0416), and the fixed save/outbox producer contract (EV3). The
//! normative contract lives in `docs/DDD.md`; these tests pin it.

use phero_driver::{compile_ddd_str, compile_evt_str, CompileInputs, DddCompilation, Severity};
use phero_ir::ddd::{BindingSource, EmissionContract, PayloadBinding, TransitionRef};
use phero_ir::events::EventModel;

const DOMAIN: &str = r#"
package nz.example.timesheet

enum PayRunStatus {
    Draft as "D" = 0
    AwaitingApproval as "A" = 1
    Posted as "P" = 2
    Reversed as "V" = 3
}

class PayRun {
    PayRunStatus status
    int total
    int[0..1] bonus
}
"#;

const EVENTS: &str = r#"
import "timesheet.mox"

event PayRunPosted version "1.0.0" {
    status: PayRunStatus;
    total: int;
}

event PayRunReversed version "1.0.0" {
    reversedTotal: int;
}

event PayRunSaved version "1.0.0" {
    total: int;
}

event RunNoted {
    note: String;
}
"#;

/// The design skeleton: `{ops}` is spliced into the service body.
fn design(ops: &str) -> String {
    format!(
        r#"
import "timesheet.mox";
import "timesheet.evt";

application Timesheet {{
    base nz.example.timesheet
    module payroll {{
        service PayRunService {{
            inject PayRunRepository;
{ops}
        }}
        entity PayRun repository PayRunRepository {{
            findById;
            save;
        }}
        machine status: PayRunStatus {{
            initial Draft;
            Draft -> AwaitingApproval via Submit;
            AwaitingApproval -> Posted via Post;
            Draft -> Reversed via Reverse;
            terminal Posted;
            terminal Reversed;
        }}
    }}
}}
"#
    )
}

fn domains() -> Vec<(String, String)> {
    vec![("timesheet.mox".to_string(), DOMAIN.to_string())]
}

fn event_models() -> Vec<(String, EventModel)> {
    let compilation = compile_evt_str(
        "timesheet.evt",
        EVENTS,
        &CompileInputs::from_domains(&domains()),
    );
    let model = compilation
        .model
        .unwrap_or_else(|| panic!("events compile: {:?}", compilation.diagnostics));
    vec![("timesheet.evt".to_string(), model)]
}

fn compile(ops: &str) -> DddCompilation {
    compile_ddd_str(
        "timesheet.ddd",
        &design(ops),
        &CompileInputs::from_domains(&domains()).with_events(event_models()),
    )
}

fn compile_without_events(ops: &str) -> DddCompilation {
    compile_ddd_str(
        "timesheet.ddd",
        &design(ops).replace("import \"timesheet.evt\";\n", ""),
        &CompileInputs::from_domains(&domains()),
    )
}

fn assert_clean(compilation: &DddCompilation) {
    assert!(
        compilation.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        compilation.diagnostics
    );
}

/// The diagnostic messages carrying `code`.
fn messages(compilation: &DddCompilation, code: &str) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.message.starts_with(code))
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

fn operation<'a>(
    model: &'a phero_ir::ddd::DddModel,
    name: &str,
) -> &'a phero_ir::ddd::ServiceOperation {
    model.modules[0].services[0]
        .operations
        .iter()
        .find(|operation| operation.name == name)
        .expect("operation exists")
}

/// The full producer lowering: an arm-scoped entry with implicit fields, an
/// unscoped entry, the resolved contract, and the fixed outbox block —
/// surviving the Stage 8 companion fill.
#[test]
fn an_arm_scoped_emission_lowers_its_arm_payload_contract_and_outbox_block() {
    let compilation = compile(
        "            post => PayRunRepository.save emits PayRunPosted on Post, PayRunSaved transition Post;",
    );
    assert_clean(&compilation);
    let model = compilation.model.expect("artifact compiles");
    let post = operation(&model, "post");
    assert_eq!(post.emission, Some(EmissionContract::outbox()));
    let refs = &post.emitted_refs;
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].arm, Some(TransitionRef::new("Post")));
    assert_eq!(refs[0].contract.as_deref(), Some("timesheet.evt"));
    assert_eq!(
        refs[0].payload,
        vec![
            PayloadBinding::new("status", "self.status", BindingSource::Implicit),
            PayloadBinding::new("total", "self.total", BindingSource::Implicit),
        ]
    );
    assert_eq!(refs[1].arm, None);
    assert_eq!(
        refs[1].payload,
        vec![PayloadBinding::new(
            "total",
            "self.total",
            BindingSource::Implicit
        )]
    );
}

/// An explicit binding is recorded verbatim, in the event's field order.
#[test]
fn an_explicit_binding_is_recorded_as_authored() {
    let compilation = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed on Reverse { reversedTotal = self.total; } transition Reverse;",
    );
    assert_clean(&compilation);
    let model = compilation.model.expect("artifact compiles");
    assert_eq!(
        operation(&model, "reverse").emitted_refs[0].payload,
        vec![PayloadBinding::new(
            "reversedTotal",
            "self.total",
            BindingSource::Explicit
        )]
    );
}

/// The JSON shape pins the wire keys: `arm`, `payload`, `emission`.
#[test]
fn the_wire_shape_carries_arm_payload_and_emission() {
    let compilation = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed on Reverse { reversedTotal = self.total; } transition Reverse;",
    );
    let model = compilation.model.expect("artifact compiles");
    let json = serde_json::to_value(operation(&model, "reverse")).unwrap();
    assert_eq!(
        json["emittedRefs"][0],
        serde_json::json!({
            "name": "PayRunReversed",
            "contract": "timesheet.evt",
            "arm": {"trigger": "Reverse"},
            "payload": [{"field": "reversedTotal", "expr": "self.total", "source": "explicit"}]
        })
    );
    assert_eq!(
        json["emission"],
        serde_json::json!({
            "publication": "transactionalOutbox",
            "delivery": "atLeastOnce",
            "firing": "afterCommitOnOwningArm"
        })
    );
}

/// An operation that emits nothing carries no emission block (the
/// byte-identity discipline).
#[test]
fn a_non_emitting_operation_carries_no_emission_block() {
    let compilation = compile("            submit => PayRunRepository.save transition Submit;");
    assert_clean(&compilation);
    let model = compilation.model.expect("artifact compiles");
    let json = serde_json::to_value(operation(&model, "submit")).unwrap();
    assert!(json.get("emission").is_none());
    assert!(json.get("emittedRefs").is_none());
}

/// E0409 — an `on` arm on an operation with no transition binding.
#[test]
fn an_arm_without_a_transition_is_e0409() {
    let compilation =
        compile("            post => PayRunRepository.save emits PayRunSaved on Post;");
    assert_eq!(
        messages(&compilation, "E0409"),
        vec![
            "E0409 emission 'PayRunSaved' on operation 'post' of service 'PayRunService' is \
             scoped to arm 'Post', but the operation binds no transition"
                .to_string()
        ]
    );
    assert!(compilation.model.is_none());
}

/// E0409 also covers a declared operation (no transition is legal there).
#[test]
fn an_arm_on_a_declared_operation_is_e0409() {
    let compilation = compile("            boolean note(String note) emits RunNoted on Post;");
    assert_eq!(messages(&compilation, "E0409").len(), 1);
}

/// E0410 — the arm names a trigger the operation does not fire.
#[test]
fn an_arm_naming_another_trigger_is_e0410() {
    let compilation = compile(
        "            post => PayRunRepository.save emits PayRunSaved on Reverse transition Post;",
    );
    let found = messages(&compilation, "E0410");
    assert_eq!(
        found,
        vec![
            "E0410 emission 'PayRunSaved' on operation 'post' of service 'PayRunService' is \
             scoped to arm 'Reverse', but the operation fires 'Post'"
                .to_string()
        ]
    );
}

/// E0410 — a qualifier naming another machine's enum differs from the
/// bound transition's qualifier; an unqualified arm against a qualified
/// binding is accepted.
#[test]
fn a_differing_arm_qualifier_is_e0410_but_an_unqualified_arm_is_accepted() {
    let differing = compile(
        "            post => PayRunRepository.save emits PayRunSaved on Other.Post transition PayRunStatus.Post;",
    );
    assert_eq!(messages(&differing, "E0410").len(), 1);
    let unqualified = compile(
        "            post => PayRunRepository.save emits PayRunSaved on Post transition PayRunStatus.Post;",
    );
    assert_clean(&unqualified);
}

/// An unresolved transition binding (E0350) does not cascade into E0410.
#[test]
fn an_unresolved_transition_does_not_cascade_into_the_arm_check() {
    let compilation = compile(
        "            post => PayRunRepository.save emits PayRunSaved on Bogus transition Bogus;",
    );
    assert_eq!(messages(&compilation, "E0350").len(), 1);
    assert!(messages(&compilation, "E0410").is_empty());
}

/// E0411 — a binding names a field the event does not declare.
#[test]
fn a_binding_naming_an_unknown_field_is_e0411_with_did_you_mean() {
    let compilation = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed { reversdTotal = self.total; } transition Reverse;",
    );
    let unknown = messages(&compilation, "E0411");
    assert_eq!(
        unknown,
        vec![
            "E0411 payload of emission 'PayRunReversed' on operation 'reverse' of service \
             'PayRunService' binds unknown field 'reversdTotal'"
                .to_string()
        ]
    );
    let help = compilation
        .diagnostics
        .iter()
        .find(|(_, d)| d.message.starts_with("E0411"))
        .and_then(|(_, d)| d.help.clone());
    assert_eq!(help.as_deref(), Some("did you mean 'reversedTotal'?"));
    // The real field is then unbound — the record has no `reversedTotal`.
    assert_eq!(messages(&compilation, "E0413").len(), 1);
}

/// E0412 — the same field bound twice.
#[test]
fn a_field_bound_twice_is_e0412() {
    let compilation = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed { reversedTotal = self.total; reversedTotal = 0; } transition Reverse;",
    );
    assert_eq!(messages(&compilation, "E0412").len(), 1);
}

/// E0413 — a field with no explicit binding and no same-name source.
#[test]
fn an_unbound_field_is_e0413() {
    let compilation = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed transition Reverse;",
    );
    assert_eq!(
        messages(&compilation, "E0413"),
        vec![
            "E0413 payload field 'reversedTotal' of emission 'PayRunReversed' on operation \
             'reverse' of service 'PayRunService' is unbound"
                .to_string()
        ]
    );
}

/// E0414 — a binding whose type is not exactly the field's (no widening,
/// no Option coercion), and a binding that does not type-check.
#[test]
fn a_mistyped_or_ill_typed_binding_is_e0414() {
    let optional = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed { reversedTotal = self.bonus; } transition Reverse;",
    );
    let found = messages(&optional, "E0414");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("expects int, found Option<int>"),
        "{found:?}"
    );

    let coalesced = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed { reversedTotal = self.bonus ?: 0; } transition Reverse;",
    );
    assert_clean(&coalesced);

    let unknown = compile(
        "            reverse => PayRunRepository.save emits PayRunReversed { reversedTotal = self.nothing; } transition Reverse;",
    );
    assert_eq!(messages(&unknown, "E0414").len(), 1);
}

/// E0414 — an implicit source both a parameter and an own-record feature
/// is ambiguous; writing the binding explicitly resolves it.
#[test]
fn an_ambiguous_implicit_source_is_e0414() {
    let ambiguous = compile("            PayRun record(int total) emits PayRunSaved;");
    let found = messages(&ambiguous, "E0414");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("is ambiguous"), "{found:?}");
    let explicit =
        compile("            PayRun record(int total) emits PayRunSaved { total = total; };");
    assert_clean(&explicit);
}

/// A declared operation's parameters fill same-name fields implicitly.
#[test]
fn a_declared_operation_binds_its_parameters_implicitly() {
    let compilation = compile("            boolean note(String note) emits RunNoted;");
    assert_clean(&compilation);
    let model = compilation.model.expect("artifact compiles");
    assert_eq!(
        operation(&model, "note").emitted_refs[0].payload,
        vec![PayloadBinding::new("note", "note", BindingSource::Implicit)]
    );
}

/// E0415 — a protected operation emits (a warning; the artifact lowers).
#[test]
fn a_protected_emitting_operation_warns_e0415() {
    let compilation = compile("            protected boolean note(String note) emits RunNoted;");
    let warnings: Vec<_> = compilation
        .diagnostics
        .iter()
        .filter(|(_, d)| d.message.starts_with("E0415"))
        .collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].1.severity, Severity::Warning);
    assert!(compilation.model.is_some());
}

/// E0416 — the same event twice in one clause.
#[test]
fn a_duplicate_emission_is_e0416() {
    let compilation = compile("            boolean note(String note) emits RunNoted, RunNoted;");
    assert_eq!(messages(&compilation, "E0416").len(), 1);
}

/// Without the `.evt` contract, explicit bindings are still parsed and
/// typed (never deferred), but field matching and implicit completion are
/// skipped: the payload is explicit-only and `contract` is absent.
#[test]
fn without_the_event_contract_the_payload_is_explicit_only_but_still_typed() {
    let compilation = compile_without_events(
        "            reverse => PayRunRepository.save emits PayRunReversed on Reverse { reversedTotal = self.total; } transition Reverse;",
    );
    assert_clean(&compilation);
    let model = compilation.model.expect("artifact compiles");
    let reference = &operation(&model, "reverse").emitted_refs[0];
    assert_eq!(reference.contract, None);
    assert_eq!(reference.arm, Some(TransitionRef::new("Reverse")));
    assert_eq!(
        reference.payload,
        vec![PayloadBinding::new(
            "reversedTotal",
            "self.total",
            BindingSource::Explicit
        )]
    );

    let ill_typed = compile_without_events(
        "            reverse => PayRunRepository.save emits PayRunReversed { reversedTotal = self.nothing; } transition Reverse;",
    );
    assert_eq!(messages(&ill_typed, "E0414").len(), 1);
}
