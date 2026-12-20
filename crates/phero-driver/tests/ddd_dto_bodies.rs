//! pherolang#527: a statement body reads its DTO input. A DTO-typed
//! parameter exposes its readable members — so a composite's step can say
//! which existing record it updates, moves through its machine, deletes, or
//! reads — and a body operation may carry its own `transition` binding. The
//! valid shapes' golden is `tests/conformance/ddd/composites.ddd.json`
//! (`ddd_golden.rs`); these are the typing rules and the refusals, one
//! inline design each.

use phero_driver::{compile_ddd_str, CompileInputs, DddCompilation};
use phero_expr::stmt::{Stmt, StmtBody};
use phero_ir::ddd::{ServiceOperation, StepBinding};

const DOMAIN: &str = r#"
package nz.example.hiring

class Person {
    id String id
    String name
}

enum WorkerStatus {
    Pending = 0
    Active = 1
}

class Worker {
    id String id
    refers Person[1] person
    String role
    WorkerStatus status
}

class Employment {
    id String id
    refers Worker[1] worker
    refers Person[1] manager
    refers Person[0..1] mentor
    String startDate
}
"#;

fn inputs() -> CompileInputs {
    CompileInputs::from_domains(&[("domain.mox".to_string(), DOMAIN.to_string())])
}

/// The hiring application with `ops` added to `WorkerService`, `people`
/// added to the `people` module, and `staff` added to the `staff` module.
fn design(ops: &str, people: &str, staff: &str) -> String {
    format!(
        r#"import "domain.mox";

application Hiring {{
    base nz.example.hiring
    module people {{
        service PersonService {{
            inject PersonRepository;
            Person enrol(PersonDraft draft) => PersonRepository {{
                let person = self.create(draft);
                return person;
            }}
        }}
        entity Person repository PersonRepository {{
            findById;
            save;
            Person create(PersonDraft draft);
        }}
        dto PersonDraft {{
            String name;
        }}
        {people}
    }}
    module staff {{
        service WorkerService {{
            inject WorkerRepository;
            Worker register(WorkerDraft draft) => WorkerRepository {{
                let worker = self.create(draft);
                return worker;
            }}
            {ops}
        }}
        entity Worker repository WorkerRepository {{
            findById;
            save;
            delete;
            Worker create(WorkerDraft draft);
        }}
        machine status: WorkerStatus {{
            initial Pending;
            Pending -> Active via Activate;
            terminal Active;
        }}
        entity Employment repository EmploymentRepository {{
            findById;
            save;
        }}
        dto WorkerDraft from Worker {{
            person = person.id;
            role;
        }}
        dto WorkerRef from Worker {{
            worker = id;
        }}
        dto WorkerKey from Worker {{
            id;
        }}
        dto WorkerView from Worker {{
            worker = id;
            label = role + "!";
        }}
        dto EmploymentDraft from Employment {{
            worker = worker.id;
            manager = manager.id;
            mentor = mentor.id;
            startDate;
        }}
        dto WorkerChange {{
            String workerId;
            String role;
            PersonDraft contact;
        }}
        {staff}
    }}
}}
"#
    )
}

fn compile(ops: &str) -> DddCompilation {
    compile_full(ops, "", "")
}

fn compile_full(ops: &str, people: &str, staff: &str) -> DddCompilation {
    compile_ddd_str("app.ddd", &design(ops, people, staff), &inputs())
}

fn messages(compilation: &DddCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

fn operation<'m>(compilation: &'m DddCompilation, name: &str) -> &'m ServiceOperation {
    compilation
        .model
        .as_ref()
        .unwrap_or_else(|| panic!("expected a clean compile: {:?}", messages(compilation)))
        .modules
        .iter()
        .flat_map(|module| module.services.iter())
        .flat_map(|service| service.operations.iter())
        .find(|operation| operation.name == name)
        .expect("the operation")
}

fn body(operation: &ServiceOperation) -> StmtBody {
    serde_json::from_str(operation.bodies.get("stmt").expect("a checked body"))
        .expect("the canonical statement body")
}

/// Asserts the compile failed and one diagnostic carries every `parts`.
fn refused_with(compilation: &DddCompilation, parts: &[&str]) {
    let all = messages(compilation);
    assert!(compilation.model.is_none(), "expected a refusal: {all:?}");
    assert!(
        all.iter()
            .any(|message| parts.iter().all(|part| message.contains(part))),
        "expected a diagnostic with {parts:?}, got {all:?}"
    );
}

#[test]
fn a_reference_id_member_reads_the_key_of_the_record_it_refers_to() {
    let compilation = compile(
        "Worker byEmployment(EmploymentDraft draft) throws NotFound => WorkerRepository {
             let worker = self.findById(draft.worker.id) else error NotFound(\"Worker\", draft.worker.id);
             return worker;
         }",
    );
    let lowered = body(operation(&compilation, "byEmployment"));
    let Stmt::LetElse { expr, .. } = &lowered.stmts[0] else {
        panic!("a let-else: {lowered:?}");
    };
    // The member path lands verbatim; the IR is unchanged.
    assert_eq!(expr, "self.findById(draft.worker.id)");
}

#[test]
fn a_renamed_identity_selection_refers_to_the_source_record() {
    let compilation = compile(
        "Worker activate(WorkerRef ref) throws NotFound => WorkerRepository {
             let worker = self.findById(ref.worker.id) else error NotFound(\"Worker\", ref.worker.id);
             return worker;
         }",
    );
    assert!(operation(&compilation, "activate")
        .bodies
        .contains_key("stmt"));
}

#[test]
fn an_unrenamed_identity_selection_stays_the_plain_key() {
    let compilation = compile(
        "Worker find(WorkerKey input) throws NotFound => WorkerRepository {
             let worker = self.findById(input.id) else error NotFound(\"Worker\", input.id);
             return worker;
         }",
    );
    assert!(operation(&compilation, "find").bodies.contains_key("stmt"));
    refused_with(
        &compile(
            "Worker find(WorkerKey input) throws NotFound => WorkerRepository {
                 let worker = self.findById(input.id.id) else error NotFound(\"Worker\", input.id);
                 return worker;
             }",
        ),
        &["E0360", "let-else 'worker'"],
    );
}

#[test]
fn a_declared_member_has_its_declared_type() {
    // `workerId` is the key itself; `role` assigns a `String` feature; a
    // nested DTO member reads through to its own members.
    let compilation = compile(
        "Worker change(WorkerChange change) throws NotFound => WorkerRepository {
             let worker = self.findById(change.workerId) else error NotFound(\"Worker\", change.contact.name);
             worker.role = change.role;
             let saved = self.save(worker);
             return saved;
         }",
    );
    assert!(operation(&compilation, "change")
        .bodies
        .contains_key("stmt"));
}

#[test]
fn a_select_member_has_the_source_feature_type() {
    // `role` is a `String`: assigning it to the `Person`-typed reference
    // is the typing error.
    refused_with(
        &compile(
            "Worker retag(WorkerDraft draft) throws NotFound => WorkerRepository {
                 let worker = self.findById(draft.person.id) else error NotFound(\"Worker\", draft.role);
                 worker.person = draft.role;
                 return worker;
             }",
        ),
        &["E0360", "assign 'worker.person'"],
    );
}

#[test]
fn delete_takes_a_member_key() {
    let compilation = compile(
        "Worker remove(WorkerRef ref) throws NotFound => WorkerRepository {
             let worker = self.findById(ref.worker.id) else error NotFound(\"Worker\", ref.worker.id);
             let deleted = self.delete(ref.worker.id);
             return worker;
         }",
    );
    let lowered = body(operation(&compilation, "remove"));
    let Stmt::Let { expr, .. } = &lowered.stmts[1] else {
        panic!("a let: {lowered:?}");
    };
    assert_eq!(expr, "self.delete(ref.worker.id)");
}

#[test]
fn a_dto_declared_in_a_later_module_is_readable() {
    // `people`'s body reads `PersonRename`, declared in `staff` after it.
    let compilation = compile_full(
        "",
        "service RenameService {
             inject PersonRepository;
             Person rename(PersonRename change) throws NotFound => PersonRepository {
                 let person = self.findById(change.person.id) else error NotFound(\"Person\", change.person.id);
                 person.name = change.name;
                 let saved = self.save(person);
                 return saved;
             }
         }",
        "dto PersonRename from Person {
             person = id;
             name;
         }",
    );
    assert!(operation(&compilation, "rename")
        .bodies
        .contains_key("stmt"));
}

#[test]
fn reading_a_derive_member_is_refused_naming_the_dto_and_the_member() {
    refused_with(
        &compile(
            "Worker peek(WorkerView view) throws NotFound => WorkerRepository {
                 let worker = self.findById(view.label) else error NotFound(\"Worker\", view.label);
                 return worker;
             }",
        ),
        &[
            "E0360",
            "dto member `label` of `WorkerView` is derived",
            "output-only",
        ],
    );
}

#[test]
fn reading_an_unknown_member_is_refused_naming_the_dto_and_the_member() {
    refused_with(
        &compile(
            "Worker peek(WorkerRef ref) throws NotFound => WorkerRepository {
                 let worker = self.findById(ref.nope) else error NotFound(\"Worker\", ref.worker.id);
                 return worker;
             }",
        ),
        &["E0360", "unknown feature `nope` on class `WorkerRef`"],
    );
}

#[test]
fn a_dto_member_cannot_be_assigned() {
    refused_with(
        &compile(
            "Worker peek(WorkerChange change) throws NotFound => WorkerRepository {
                 change.role = \"x\";
                 let worker = self.findById(change.workerId) else error NotFound(\"Worker\", change.workerId);
                 return worker;
             }",
        ),
        &["E0360", "assign 'change.role'"],
    );
}

#[test]
fn a_body_operation_binds_its_receivers_machine_transition() {
    let compilation = compile(
        "Worker activate(WorkerRef ref) transition Activate throws NotFound => WorkerRepository {
             let worker = self.findById(ref.worker.id) else error NotFound(\"Worker\", ref.worker.id);
             let saved = self.save(worker);
             return saved;
         }",
    );
    let activate = operation(&compilation, "activate");
    let transition = activate.transition.as_ref().expect("the bound transition");
    assert_eq!(transition.trigger, "Activate");
    assert_eq!(activate.body_receiver.as_deref(), Some("WorkerRepository"));
}

#[test]
fn a_body_operation_transition_names_a_trigger_of_the_receivers_machine() {
    refused_with(
        &compile(
            "Worker activate(WorkerRef ref) transition Retire throws NotFound => WorkerRepository {
                 let worker = self.findById(ref.worker.id) else error NotFound(\"Worker\", ref.worker.id);
                 return worker;
             }",
        ),
        &["E0350", "'Retire'", "operation 'activate'"],
    );
}

#[test]
fn a_body_operation_transition_needs_a_machine_on_the_receivers_class() {
    refused_with(
        &compile_full(
            "",
            "",
            "service EmploymentService {
                 inject EmploymentRepository;
                 Employment confirm(EmploymentDraft draft) transition Activate throws NotFound => EmploymentRepository {
                     let employment = self.findById(draft.worker.id) else error NotFound(\"Employment\", draft.worker.id);
                     return employment;
                 }
             }",
        ),
        &["E0350", "carries no machine"],
    );
}

#[test]
fn a_body_less_declared_operation_still_carries_no_transition() {
    refused_with(
        &compile("Worker activate(WorkerRef ref) transition Activate;"),
        &["E0351", "declares its own signature and no body"],
    );
}

#[test]
fn a_transition_step_binds_the_record_an_earlier_step_returns() {
    let compilation = compile_full(
        "Worker activate(WorkerRef ref) transition Activate throws NotFound => WorkerRepository {
             let worker = self.findById(ref.worker.id) else error NotFound(\"Worker\", ref.worker.id);
             let saved = self.save(worker);
             return saved;
         }",
        "",
        "service OnboardingService {
             inject PersonService;
             inject WorkerService;
             onboard => [PersonService.enrol, WorkerService.register, WorkerService.activate] throws NotFound;
         }",
    );
    let onboard = operation(&compilation, "onboard");
    assert_eq!(onboard.steps[1].bindings, [StepBinding::new("person", 0)]);
    assert_eq!(onboard.steps[2].bindings, [StepBinding::new("worker", 1)]);
    assert!(onboard.transition.is_none());
}
