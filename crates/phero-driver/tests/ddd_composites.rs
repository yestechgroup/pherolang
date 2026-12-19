//! pherolang#525: composite service operations — several aggregates, one
//! unit of work (`name => [Service.op, …]`, E0433–E0440, plus the E0377
//! throws superset). The valid shape's golden is
//! `tests/conformance/ddd/composites.ddd.json` (`ddd_golden.rs`); these are
//! the refusals and the binding rules, one inline design each.

use phero_driver::{compile_ddd_str, CompileInputs, DddCompilation};
use phero_ir::ddd::{ServiceOperation, StepBinding};

const DOMAIN: &str = r#"
package nz.example.hiring

class Person {
    id String id
    String name
}

class Worker {
    id String id
    refers Person[1] person
    String role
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

/// The hiring application with `ops` added to `OnboardingService` and
/// `extra` added to the `staff` module.
fn design(ops: &str, extra: &str) -> String {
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
            Person enrolAgain(PersonDraft draft) => PersonRepository {{
                let person = self.create(draft);
                return person;
            }}
            protected Person enrolQuietly(PersonDraft draft) => PersonRepository {{
                let person = self.create(draft);
                return person;
            }}
            Person draftOnly(PersonDraft draft);
            enrolByRef => PersonRepository.save;
            Person enrolRaw(String name) throws NotFound => PersonRepository {{
                let person = self.findById(name) else error NotFound("Person", name);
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
    }}
    module staff {{
        service WorkerService {{
            inject WorkerRepository;
            Worker register(WorkerDraft draft) throws Conflict => WorkerRepository {{
                let worker = self.create(draft);
                return worker;
            }}
            Worker registerById(WorkerByIdDraft draft) => WorkerRepository {{
                let worker = self.createById(draft);
                return worker;
            }}
        }}
        service EmploymentService {{
            inject EmploymentRepository;
            Employment start(EmploymentDraft draft) => EmploymentRepository {{
                let employment = self.create(draft);
                return employment;
            }}
        }}
        service OnboardingService {{
            inject PersonService;
            inject WorkerService;
            inject EmploymentService;
            inject WorkerRepository;
            {ops}
        }}
        {extra}
        entity Worker repository WorkerRepository {{
            findById;
            save;
            Worker create(WorkerDraft draft);
            Worker createById(WorkerByIdDraft draft);
        }}
        entity Employment repository EmploymentRepository {{
            findById;
            save;
            Employment create(EmploymentDraft draft);
        }}
        dto WorkerDraft from Worker {{
            person = person.id;
            role;
        }}
        dto WorkerByIdDraft {{
            String personId;
            String role;
        }}
        dto EmploymentDraft from Employment {{
            worker = worker.id;
            manager = manager.id;
            mentor = mentor.id;
            startDate;
        }}
    }}
}}
"#
    )
}

fn compile(ops: &str) -> DddCompilation {
    compile_with(ops, "")
}

fn compile_with(ops: &str, extra: &str) -> DddCompilation {
    compile_ddd_str("app.ddd", &design(ops, extra), &inputs())
}

fn messages(compilation: &DddCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

/// Asserts the compile failed with exactly the diagnostics carrying `code`
/// (at least one), and returns their messages.
fn refused(compilation: &DddCompilation, code: &str) -> Vec<String> {
    let all = messages(compilation);
    assert!(compilation.model.is_none(), "expected a refusal: {all:?}");
    let matching: Vec<String> = all
        .iter()
        .filter(|message| message.starts_with(code))
        .cloned()
        .collect();
    assert!(!matching.is_empty(), "expected {code}, got {all:?}");
    assert_eq!(
        matching.len(),
        all.len(),
        "only {code} diagnostics expected: {all:?}"
    );
    matching
}

fn composite<'m>(compilation: &'m DddCompilation, name: &str) -> &'m ServiceOperation {
    compilation
        .model
        .as_ref()
        .unwrap_or_else(|| panic!("expected a clean compile: {:?}", messages(compilation)))
        .modules
        .iter()
        .flat_map(|module| module.services.iter())
        .flat_map(|service| service.operations.iter())
        .find(|operation| operation.name == name)
        .expect("the composite")
}

#[test]
fn a_two_step_composite_binds_the_earlier_record_implicitly() {
    let compilation =
        compile("hire => [PersonService.enrol, WorkerService.register] throws Conflict;");
    let hire = composite(&compilation, "hire");
    assert_eq!(hire.steps.len(), 2);
    assert!(hire.steps[0].bindings.is_empty());
    assert_eq!(hire.steps[1].bindings, [StepBinding::new("person", 0)]);
    assert_eq!(
        hire.steps[1]
            .service_ref
            .as_ref()
            .map(|target| target.qualified_name.as_str()),
        Some("Hiring.staff.WorkerService")
    );
    assert!(hire.return_type.is_none() && hire.params.is_empty() && hire.bodies.is_empty());
}

#[test]
fn an_explicit_binding_names_the_earlier_step() {
    let compilation = compile(
        "onboard => [PersonService.enrol, WorkerService.register, \
         EmploymentService.start { manager = enrol }] throws Conflict;",
    );
    let onboard = composite(&compilation, "onboard");
    // `mentor` shares `manager`'s class: the explicit binding names the
    // class, so `mentor` stays request input instead of being ambiguous.
    assert_eq!(
        onboard.steps[2].bindings,
        [
            StepBinding::new("worker", 1),
            StepBinding::new("manager", 0)
        ]
    );
}

#[test]
fn an_explicit_binding_may_qualify_its_source_and_bind_an_id_typed_member() {
    let compilation = compile(
        "hire => [PersonService.enrol, WorkerService.registerById { personId = \
         PersonService.enrol }];",
    );
    let hire = composite(&compilation, "hire");
    assert_eq!(hire.steps[1].bindings, [StepBinding::new("personId", 0)]);
}

#[test]
fn an_id_typed_member_never_binds_implicitly() {
    let compilation = compile("hire => [PersonService.enrol, WorkerService.registerById];");
    assert!(composite(&compilation, "hire").steps[1].bindings.is_empty());
}

#[test]
fn an_ambiguous_implicit_binding_is_refused_naming_the_candidates() {
    // Two members of the step's input (`manager`, `mentor`) refer to the
    // `Person` the first step returns.
    let compilation = compile(
        "onboard => [PersonService.enrol, WorkerService.register, EmploymentService.start] \
         throws Conflict;",
    );
    let found = refused(&compilation, "E0439");
    assert!(found[0].contains("'manager', 'mentor'"), "{found:?}");
    assert!(found[0].contains("'PersonService.enrol'"), "{found:?}");
}

#[test]
fn two_earlier_steps_returning_the_class_are_ambiguous() {
    let compilation = compile(
        "hire => [PersonService.enrol, PersonService.enrolAgain, WorkerService.register] \
         throws Conflict;",
    );
    let found = refused(&compilation, "E0439");
    assert!(
        found[0].contains("'PersonService.enrol', 'PersonService.enrolAgain'"),
        "{found:?}"
    );
}

#[test]
fn a_protected_step_is_refused() {
    let found = refused(
        &compile("hire => [PersonService.enrolQuietly, WorkerService.register] throws Conflict;"),
        "E0434",
    );
    assert!(found[0].contains("is protected"), "{found:?}");
}

#[test]
fn a_nested_composite_is_refused() {
    let compilation = compile_with(
        "hire => [PersonService.enrol, WorkerService.register] throws Conflict;",
        "service TeamService {
            inject OnboardingService;
            team => [OnboardingService.hire] throws Conflict;
        }",
    );
    let found = refused(&compilation, "E0436");
    assert!(found[0].contains("is itself a composite"), "{found:?}");
}

#[test]
fn an_abstract_step_and_a_delegation_step_are_refused() {
    let found = refused(
        &compile("hire => [PersonService.draftOnly, PersonService.enrolByRef];"),
        "E0435",
    );
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("abstract hook"), "{found:?}");
    assert!(found[1].contains("delegation"), "{found:?}");
}

#[test]
fn a_step_input_must_be_one_dto() {
    let found = refused(&compile("hire => [PersonService.enrolRaw];"), "E0437");
    assert!(found[0].contains("takes 'name'"), "{found:?}");
}

#[test]
fn unknown_and_repeated_steps_are_refused() {
    let found = refused(
        &compile(
            "hire => [PersonService.enrol, PersonService.missing, WorkerRepository.save, \
             StrangerService.go, PersonService.enrol];",
        ),
        "E0433",
    );
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found[0].contains("has no operation 'missing'"), "{found:?}");
    assert!(
        found[1].contains("'WorkerRepository' is not a service"),
        "{found:?}"
    );
    assert!(
        found[2].contains("does not inject 'StrangerService'"),
        "{found:?}"
    );
    assert!(found[3].contains("already listed"), "{found:?}");
}

#[test]
fn invalid_explicit_bindings_are_refused() {
    let found = refused(
        &compile(
            "onboard => [PersonService.enrol, WorkerService.register { person = register }, \
             EmploymentService.start { nope = enrol, worker = enrol, manager = later, \
             mentor = enrol, mentor = enrol }] throws Conflict;",
        ),
        "E0438",
    );
    let joined = found.join("\n");
    assert!(joined.contains("which is the step itself"), "{joined}");
    assert!(joined.contains("names no member of its input"), "{joined}");
    assert!(
        joined.contains("cannot hold the identity of the 'Person' record"),
        "{joined}"
    );
    assert!(joined.contains("which is not a step"), "{joined}");
    assert!(joined.contains("binds the member twice"), "{joined}");
}

#[test]
fn a_later_step_is_not_a_binding_source() {
    let found = refused(
        &compile(
            "hire => [WorkerService.register { person = enrol }, PersonService.enrol] \
             throws Conflict;",
        ),
        "E0438",
    );
    assert!(found[0].contains("which is a later step"), "{found:?}");
}

#[test]
fn a_composite_carries_no_transition_guard_or_invokes() {
    let found = refused(
        &compile(
            "hire => [PersonService.enrol, WorkerService.register] invokes Risk \
             transition Submit throws Conflict when (true);",
        ),
        "E0440",
    );
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn a_composite_throws_covers_every_step() {
    let found = refused(
        &compile("hire => [PersonService.enrol, WorkerService.register];"),
        "E0377",
    );
    assert!(
        found[0].contains("narrows the throws of step 'WorkerService.register'"),
        "{found:?}"
    );
}

#[test]
fn emits_on_a_composite_binds_the_step_records() {
    let compilation = compile(
        "hire => [PersonService.enrol, WorkerService.register] capability Onboard \
         emits WorkerOnboarded { workerId = register.id; personId = enrol.id; } \
         throws Conflict;",
    );
    let hire = composite(&compilation, "hire");
    assert_eq!(hire.capabilities, ["Onboard"]);
    assert_eq!(hire.emits, ["WorkerOnboarded"]);
    assert!(hire.emission.is_some());
    let payload: Vec<(&str, &str)> = hire.emitted_refs[0]
        .payload
        .iter()
        .map(|binding| (binding.field.as_str(), binding.expr.as_str()))
        .collect();
    assert_eq!(
        payload,
        [("workerId", "register.id"), ("personId", "enrol.id")]
    );
}

#[test]
fn a_composite_payload_types_against_the_step_records() {
    let found = refused(
        &compile(
            "hire => [PersonService.enrol, WorkerService.register] emits WorkerOnboarded \
             { workerId = register.nope; } throws Conflict;",
        ),
        "E0414",
    );
    assert!(found[0].contains("nope"), "{found:?}");
}

#[test]
fn a_composite_emission_takes_no_arm() {
    refused(
        &compile(
            "hire => [PersonService.enrol, WorkerService.register] emits WorkerOnboarded \
             on Submit throws Conflict;",
        ),
        "E0409",
    );
}
