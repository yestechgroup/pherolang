//! Span index for `.ddd` design sources (issue pherolang#245).
//!
//! Definitions are the graph's design nodes: the application, its modules,
//! services and service operations, designed repositories and their
//! operations, search projections, the DTO boundaries (a projection or a
//! standalone `dto` design; a mirror's boundary is its source class), the
//! per-class state machines, their transitions, and the aggregate roots'
//! child-scoped operations — every name derived through [`crate::graph::ids`],
//! so the span table and the node table cannot drift.
//!
//! A source without an `application` declaration yields an empty index: the
//! graph would fall back to the file stem for the application's name, which a
//! path-free index cannot know, and such a source is already a reported
//! syntax error.
//!
//! References follow the issue's hint table: `capability X` clauses name
//! capabilities, `invokes`/`inject decision` name decisions or decision
//! services, `emits` names events, `inject`/body-receiver names name
//! repositories, design and search class names name domain classes,
//! `=> Repo.op` delegations name repository operations, machine `via`
//! triggers name transitions, and a `case "<path>";` member names the case
//! its `.cmmn` file declares (by path — pherolang#454). Binding is the graph
//! index's job.

use phero_syntax::ast::{DddDecisionRef, DddDesign, DddModule};

use phero_ir::graph::kinds;

use super::surface::{ReferenceContext, SurfaceIndex};
use crate::graph::ids;

/// The DTO boundary name that owns a definition node (DD3): every
/// projection and standalone DTO. A mirror DTO's boundary name is its source
/// class — the class reference points at the domain node — so it has no
/// definition of its own.
fn dto_boundary_name(design: &DddDesign) -> Option<&str> {
    if design.stereotype != phero_syntax::ast::DddStereotype::Dto {
        return None;
    }
    match (&design.dto_source, &design.dto_members) {
        (None, None) => None,
        _ => Some(design.class.text.as_str()),
    }
}

/// Builds the span index for one `.ddd` source. A source that does not parse
/// (or declares no application) yields an empty index; this never panics.
pub fn ddd_index(source: &str) -> SurfaceIndex {
    ddd_index_with_application(source, None)
}

/// Builds the span index for one `.ddd` source, optionally supplying the
/// root application's name for a **fragment** (DD8, issue pherolang#305).
/// A root supplies its own name; a fragment needs the caller's (the editor
/// resolves it through the directory snapshot). Without a name, a fragment
/// yields an empty index — never a guess.
pub fn ddd_index_with_application(source: &str, application_name: Option<&str>) -> SurfaceIndex {
    let mut index = SurfaceIndex::default();
    let Some(ast) = phero_syntax::parse_ddd(source).ast else {
        return index;
    };
    let application = ast.application.as_ref();
    let Some(name) = application
        .map(|application| application.name.text.as_str())
        .or(application_name)
    else {
        return index;
    };
    if let Some(application) = application {
        index.push_definition(
            kinds::DESIGN_APPLICATION,
            application.name.text.clone(),
            application.name.span,
            application.span,
        );
        // Application-scoped error declarations (DD7): `<App>.<Error>`.
        for error in &application.errors {
            index.push_definition(
                kinds::ERROR,
                ids::error_name(&application.name.text, &error.name.text),
                error.name.span,
                error.span,
            );
        }
        for module in &application.modules {
            module_index(&mut index, name, module);
        }
    }
    for module in &ast.fragments {
        module_index(&mut index, name, module);
    }
    index.sort();
    index
}

/// Indexes one module: its nodes and the references of its members.
fn module_index(index: &mut SurfaceIndex, application: &str, module: &DddModule) {
    let module_name = ids::module_name(application, &module.name.text);
    index.push_definition(
        kinds::MODULE,
        module_name.clone(),
        module.name.span,
        module.span,
    );
    // Module-scoped error declarations (DD7): `<App>.<module>.<Error>`.
    for error in &module.errors {
        index.push_definition(
            kinds::ERROR,
            ids::error_name(&module_name, &error.name.text),
            error.name.span,
            error.span,
        );
    }

    for service in &module.services {
        let service_name = ids::service_name(&module_name, &service.name.text);
        index.push_definition(
            kinds::SERVICE,
            service_name.clone(),
            service.name.span,
            service.span,
        );
        for operation in &service.operations {
            index.push_definition(
                kinds::SERVICE_OPERATION,
                ids::service_operation_name(&service_name, &operation.name.text),
                operation.name.span,
                operation.span,
            );
            for capability in &operation.capabilities {
                index.push_reference(
                    &[kinds::CAPABILITY],
                    capability.text.clone(),
                    capability.span,
                    ReferenceContext::Capability,
                );
            }
            for invoke in &operation.invokes {
                decision_reference(index, invoke);
            }
            for emit in &operation.emits {
                index.push_reference(
                    &[kinds::EVENT],
                    emit.event.text.clone(),
                    emit.event.span,
                    ReferenceContext::Emits,
                );
                // The `on <Trigger>` arm (epic pherolang#381) names the same
                // transition the `transition` clause does.
                if let Some(arm) = &emit.arm {
                    index.push_reference(
                        &[kinds::TRANSITION],
                        arm.trigger.text.clone(),
                        arm.trigger.span,
                        ReferenceContext::Transition,
                    );
                }
            }
            if let Some(binding) = &operation.transition {
                index.push_reference(
                    &[kinds::TRANSITION],
                    binding.trigger.text.clone(),
                    binding.trigger.span,
                    ReferenceContext::Transition,
                );
            }
            for error in &operation.throws {
                index.push_reference(
                    &[kinds::ERROR],
                    error.text.clone(),
                    error.span,
                    ReferenceContext::Throws,
                );
            }
            if let Some(receiver) = &operation.body_receiver {
                index.push_reference(
                    &[kinds::REPOSITORY],
                    receiver.text.clone(),
                    receiver.span,
                    ReferenceContext::BodyReceiver,
                );
            }
            if let Some(delegation) = &operation.delegation {
                // The whole `Repo.op` pair is the mention: the graph resolves
                // it by that suffix against the application's operations.
                index.push_reference(
                    &[kinds::REPOSITORY_OPERATION, kinds::SERVICE_OPERATION],
                    format!(
                        "{}.{}",
                        delegation.target.full_name(),
                        delegation.operation.text
                    ),
                    delegation.span,
                    ReferenceContext::DelegationForward,
                );
            }
            // A composite's steps (pherolang#525): each `Service.op` pair
            // names a service operation, resolved by that suffix.
            for step in &operation.steps {
                index.push_reference(
                    &[kinds::SERVICE_OPERATION],
                    format!("{}.{}", step.target.full_name(), step.operation.text),
                    phero_syntax::ast::Span::from(step.target.span.start..step.operation.span.end),
                    ReferenceContext::CompositeStep,
                );
            }
        }
        for dependency in &service.dependencies {
            index.push_reference(
                &[kinds::REPOSITORY],
                dependency.text.clone(),
                dependency.span,
                ReferenceContext::ServiceDependency,
            );
        }
        for dependency in &service.decision_dependencies {
            decision_reference(index, dependency);
        }
    }

    for design in &module.designs {
        // A class-backed design points at its domain class; a projection
        // points at its `from` source; a standalone DTO has no class at all
        // and only defines its boundary (DD3, pherolang#300).
        match dto_boundary_name(design) {
            Some(dto) => {
                // The boundary's own node: the graph's `dto` kind (see
                // `graph::ids::dto_name`).
                index.push_definition(
                    kinds::DTO,
                    ids::dto_name(&module_name, dto),
                    design.class.span,
                    design.span,
                );
                if let Some(source) = &design.dto_source {
                    index.push_reference(
                        &[kinds::CLASS],
                        source.full_name(),
                        source.span,
                        ReferenceContext::DesignClass,
                    );
                }
            }
            None => index.push_reference(
                &[kinds::CLASS],
                design.class.text.clone(),
                design.class.span,
                ReferenceContext::DesignClass,
            ),
        }
        if let Some(repository) = &design.repository {
            let repository_name = ids::repository_name(&module_name, &repository.name.text);
            index.push_definition(
                kinds::REPOSITORY,
                repository_name.clone(),
                repository.name.span,
                repository.span,
            );
            for operation in &repository.operations {
                index.push_definition(
                    kinds::REPOSITORY_OPERATION,
                    ids::repository_operation_name(&repository_name, &operation.name.text),
                    operation.name.span,
                    operation.span,
                );
                for error in &operation.throws {
                    index.push_reference(
                        &[kinds::ERROR],
                        error.text.clone(),
                        error.span,
                        ReferenceContext::Throws,
                    );
                }
                // DD9: a query's read authorization is a capability mention.
                for capability in &operation.capabilities {
                    index.push_reference(
                        &[kinds::CAPABILITY],
                        capability.text.clone(),
                        capability.span,
                        ReferenceContext::Capability,
                    );
                }
            }
        }
        if let Some(machine) = &design.machine {
            let machine_name = ids::state_machine_name(&module_name, &design.class.text);
            // The machine's node name ends with the designed class, so the
            // class name is its declaration site; the whole design declaration
            // (machine block included) is its range.
            index.push_definition(
                kinds::STATE_MACHINE,
                machine_name.clone(),
                design.class.span,
                design.span,
            );
            index.push_reference(
                &[kinds::FEATURE],
                machine.field.text.clone(),
                machine.field.span,
                ReferenceContext::MachineField,
            );
            index.push_reference(
                &[kinds::ENUM],
                machine.type_.name.full_name(),
                machine.type_.span,
                ReferenceContext::StateEnum,
            );
            for (name, transition) in
                ids::transition_names(&machine_name, &machine.transitions, |transition| {
                    (transition.from.text.as_str(), transition.to.text.as_str())
                })
            {
                index.push_definition(
                    kinds::TRANSITION,
                    name,
                    (transition.from.span.start..transition.to.span.end).into(),
                    transition.span,
                );
                if let Some(trigger) = &transition.trigger {
                    index.push_reference(
                        &[kinds::TRANSITION],
                        trigger.text.clone(),
                        trigger.span,
                        ReferenceContext::Transition,
                    );
                }
            }
        }
    }

    // Module-level `extend <Class> { … }` blocks: the driver merges them onto
    // the class's design as child-scoped service operations, and the graph
    // names them `<module>.<Class>.<op>`.
    for extend in &module.extends {
        for operation in &extend.operations {
            index.push_definition(
                kinds::SERVICE_OPERATION,
                ids::child_operation_name(&module_name, &extend.class.text, &operation.name.text),
                operation.name.span,
                operation.span,
            );
            for capability in &operation.capabilities {
                index.push_reference(
                    &[kinds::CAPABILITY],
                    capability.text.clone(),
                    capability.span,
                    ReferenceContext::Capability,
                );
            }
        }
    }

    // CM1 (ADR 0014; pherolang#454): an owned case is a mention of the case
    // the named file declares. The name is the path as written; the editor
    // binds it through the graph's `owns` resolution, never by name.
    for case in &module.cases {
        index.push_reference(
            &[kinds::CASE],
            case.path.clone(),
            case.path_span,
            ReferenceContext::CaseMember,
        );
    }

    for search in &module.searches {
        index.push_definition(
            kinds::SEARCH,
            ids::search_name(&module_name, &search.name.text),
            search.name.span,
            search.span,
        );
        if let Some(entity) = &search.entity {
            index.push_reference(
                &[kinds::CLASS],
                entity.full_name(),
                entity.span,
                ReferenceContext::SearchEntity,
            );
        }
        for capability in &search.capabilities {
            index.push_reference(
                &[kinds::CAPABILITY],
                capability.text.clone(),
                capability.span,
                ReferenceContext::Capability,
            );
        }
    }
}

/// Records one decision-service mention (`invokes` / `inject decision`).
fn decision_reference(index: &mut SurfaceIndex, reference: &DddDecisionRef) {
    index.push_reference(
        &[kinds::DECISION, kinds::DECISION_SERVICE],
        reference.name.full_name(),
        reference.name.span,
        ReferenceContext::Decision,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::test_support;
    use phero_testkit::fixtures;

    const SUPPORT: &str = fixtures::SUPPORT_DDD;
    const SUPPORT_DOMAIN: &str = fixtures::SUPPORT_MOX;

    fn support_index() -> (String, SurfaceIndex) {
        let source = test_support::fixture(SUPPORT);
        let index = ddd_index(&source);
        (source, index)
    }

    #[test]
    fn ddd_definitions_are_the_graph_nodes() {
        let (_, index) = support_index();
        test_support::assert_definitions_match_graph(
            &index,
            &test_support::ddd_graph(SUPPORT, SUPPORT_DOMAIN),
            SUPPORT,
        );

        // The same equality over the two fixtures the support design does not
        // exercise: a designed state machine with its transitions (payrun)
        // and module-level `extend` child operations (childops).
        for (display, domain) in [
            (fixtures::PAYRUN_DDD, fixtures::PAYRUN_MOX),
            (fixtures::CHILDOPS_DDD, fixtures::CHILDOPS_MOX),
        ] {
            let source = test_support::fixture(display);
            let index = ddd_index(&source);
            test_support::assert_definitions_match_graph(
                &index,
                &test_support::ddd_graph(display, domain),
                display,
            );
        }
    }

    #[test]
    fn a_case_member_is_a_case_reference_spanning_its_path() {
        // pherolang#454: `case "support.cmmn";` names the case its file
        // declares, by path.
        let (source, index) = support_index();
        let member = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::CaseMember)
            .expect("the case member");
        assert_eq!(member.target_kinds, &[kinds::CASE]);
        assert_eq!(member.name, "support.cmmn");
        assert_eq!(&source[member.span.start..member.span.end], "support.cmmn");
    }

    #[test]
    fn operation_capability_clause_is_a_capability_reference() {
        let (source, index) = support_index();
        let raise = index
            .references
            .iter()
            .find(|reference| {
                reference.context == ReferenceContext::Capability && reference.name == "RaiseRefund"
            })
            .expect("raiseRefund's capability clause");
        assert_eq!(raise.target_kinds, &[kinds::CAPABILITY]);
        assert_eq!(&source[raise.span.start..raise.span.end], "RaiseRefund");
        // The clause binds to the `.actor` declaration's graph name.
        assert_eq!(
            index
                .references_to(kinds::CAPABILITY, "Support.RaiseRefund")
                .len(),
            1
        );
        // The search projection carries `capability ReadTicket` too.
        assert!(index.references.iter().any(|reference| {
            reference.context == ReferenceContext::Capability && reference.name == "ReadTicket"
        }));
    }

    #[test]
    fn invokes_is_a_decision_reference() {
        let source = r#"
application Pinning {
    module lending {
        service LoanService {
            inject decision LoanAssessment version compatible;
            boolean approve() invokes LoanAssessment version "1.5.0";
        }
    }
}
"#;
        let index = ddd_index(source);
        let decisions: Vec<_> = index
            .references
            .iter()
            .filter(|reference| reference.context == ReferenceContext::Decision)
            .collect();
        assert_eq!(decisions.len(), 2, "the inject line and the invokes clause");
        for reference in &decisions {
            assert_eq!(
                reference.target_kinds,
                &[kinds::DECISION, kinds::DECISION_SERVICE]
            );
            assert_eq!(reference.name, "LoanAssessment");
        }
        assert_eq!(
            index
                .references_to(kinds::DECISION_SERVICE, "Lending.LoanAssessment")
                .len(),
            2
        );
    }

    #[test]
    fn emits_is_an_event_reference() {
        let source = r#"
application Support {
    module desk {
        service TicketService {
            boolean raise(String ticketNo) capability RaiseRefund emits TicketRaised, RefundRequested;
        }
    }
}
"#;
        let index = ddd_index(source);
        let emitted: Vec<_> = index
            .references
            .iter()
            .filter(|reference| reference.context == ReferenceContext::Emits)
            .collect();
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0].name, "TicketRaised");
        assert_eq!(emitted[0].target_kinds, &[kinds::EVENT]);
        assert_eq!(
            index
                .references_to(kinds::EVENT, "support.TicketRaised")
                .len(),
            1
        );
    }

    #[test]
    fn an_emission_arm_is_a_transition_reference() {
        let source = r#"
application Payroll {
    module payroll {
        service PayRunService {
            post => PayRunRepository.save emits PayRunPosted on PayRunStatus.Post { total = self.total; } transition PayRunStatus.Post;
        }
    }
}
"#;
        let index = ddd_index(source);
        let triggers: Vec<_> = index
            .references
            .iter()
            .filter(|reference| reference.context == ReferenceContext::Transition)
            .collect();
        // The `on` arm and the `transition` clause both name the trigger.
        assert_eq!(triggers.len(), 2);
        assert!(triggers.iter().all(|reference| reference.name == "Post"));
        assert!(triggers
            .iter()
            .all(|reference| reference.target_kinds == [kinds::TRANSITION]));
        let first = triggers[0].span;
        assert_eq!(&source[first.start..first.end], "Post");
        assert!(
            first.start < triggers[1].span.start,
            "the arm precedes the clause"
        );
    }

    #[test]
    fn machine_transition_sites_are_indexed() {
        let display = fixtures::PAYRUN_DDD;
        let source = test_support::fixture(display);
        let index = ddd_index(&source);

        let machine = index
            .definitions_of(kinds::STATE_MACHINE, "Payroll.payroll.PayRun")
            .remove(0);
        assert_eq!(
            &source[machine.name_span.start..machine.name_span.end],
            "PayRun"
        );

        let transitions: Vec<_> = index
            .definitions
            .iter()
            .filter(|definition| definition.kind == kinds::TRANSITION)
            .collect();
        assert_eq!(transitions.len(), 6, "payrun's six transitions");
        let draft = transitions
            .iter()
            .find(|definition| definition.name == "Payroll.payroll.PayRun.Draft->Calculating")
            .expect("the Draft → Calculating transition");
        assert_eq!(
            &source[draft.name_span.start..draft.name_span.end],
            "Draft -> Calculating",
            "a transition's span covers its `from -> to` pair"
        );

        // `via <Trigger>` mentions name transitions; the field and the state
        // enum are type/feature references on the machine.
        let trigger: Vec<_> = index
            .references
            .iter()
            .filter(|reference| reference.context == ReferenceContext::Transition)
            .collect();
        assert_eq!(trigger.len(), 5, "five of the six transitions carry `via`");
        assert_eq!(trigger[0].name, "Calculate");
        assert_eq!(trigger[0].target_kinds, &[kinds::TRANSITION]);
        let field = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::MachineField)
            .expect("the machine's state field");
        assert_eq!(field.name, "status");
        assert_eq!(field.target_kinds, &[kinds::FEATURE]);
        let state_enum = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::StateEnum)
            .expect("the machine's state enum");
        assert_eq!(state_enum.name, "PayRunStatus");
        assert_eq!(state_enum.target_kinds, &[kinds::ENUM]);
    }

    /// pherolang#525: each composite step's `Service.operation` pair is a
    /// service-operation reference spanning exactly the written pair.
    #[test]
    fn composite_steps_are_service_operation_references() {
        let source = "application A { module m { service S {
            inject T;
            x => [T.go { a = b }];
        } } }\n";
        let index = ddd_index(source);
        let step = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::CompositeStep)
            .expect("the composite step");
        assert_eq!(step.name, "T.go");
        assert_eq!(&source[step.span.start..step.span.end], "T.go");
        assert_eq!(step.target_kinds, &[kinds::SERVICE_OPERATION]);
    }

    #[test]
    fn design_class_and_repository_references_are_indexed() {
        let (source, index) = support_index();
        let ticket = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::DesignClass)
            .expect("the designed Ticket class");
        assert_eq!(ticket.target_kinds, &[kinds::CLASS]);
        assert_eq!(ticket.name, "Ticket");

        let injected: Vec<_> = index
            .references
            .iter()
            .filter(|reference| reference.context == ReferenceContext::ServiceDependency)
            .collect();
        assert_eq!(injected.len(), 2, "TicketRepository and TicketSearch");
        assert!(injected
            .iter()
            .all(|reference| reference.target_kinds == [kinds::REPOSITORY]));

        let forwarded: Vec<_> = index
            .references
            .iter()
            .filter(|reference| reference.context == ReferenceContext::DelegationForward)
            .collect();
        assert!(!forwarded.is_empty());
        let delete = forwarded
            .iter()
            .find(|reference| reference.name.ends_with(".delete"))
            .expect("the close → TicketRepository.delete delegation");
        assert_eq!(
            &source[delete.span.start..delete.span.end],
            "TicketRepository.delete"
        );
        assert_eq!(
            delete.target_kinds,
            &[kinds::REPOSITORY_OPERATION, kinds::SERVICE_OPERATION]
        );

        let entity = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::SearchEntity)
            .expect("the search's entity");
        assert_eq!(entity.name, "Ticket");
    }

    #[test]
    fn declared_errors_are_definitions_and_throws_is_a_reference() {
        let (source, index) = support_index();
        let definition = index
            .definitions_of(kinds::ERROR, "SupportDesk.TicketAlreadyResolved")
            .remove(0);
        assert_eq!(
            &source[definition.name_span.start..definition.name_span.end],
            "TicketAlreadyResolved",
            "an application-scoped error's definition span covers its name"
        );
        let reference = index
            .references
            .iter()
            .find(|reference| {
                reference.context == ReferenceContext::Throws
                    && reference.name == "TicketAlreadyResolved"
            })
            .expect("updateTicket's throws clause");
        assert_eq!(reference.name, "TicketAlreadyResolved");
        assert_eq!(reference.target_kinds, &[kinds::ERROR]);
        assert_eq!(
            &source[reference.span.start..reference.span.end],
            "TicketAlreadyResolved"
        );
        assert_eq!(
            index
                .references_to(kinds::ERROR, "SupportDesk.TicketAlreadyResolved")
                .len(),
            1
        );
    }

    #[test]
    fn module_scoped_errors_are_defined_under_their_module() {
        let source = concat!(
            "application Inline {\n",
            "    module m {\n",
            "        error InvoiceAlreadyIssued(String invoiceId);\n",
            "        service S { boolean pay() throws InvoiceAlreadyIssued; }\n",
            "    }\n",
            "}\n",
        );
        let index = ddd_index(source);
        let definition = index
            .definitions_of(
                kinds::ERROR,
                &ids::error_name("Inline.m", "InvoiceAlreadyIssued"),
            )
            .remove(0);
        assert_eq!(
            &source[definition.name_span.start..definition.name_span.end],
            "InvoiceAlreadyIssued"
        );
        assert!(
            index
                .definitions_of(
                    kinds::ERROR,
                    &ids::error_name("Inline", "InvoiceAlreadyIssued")
                )
                .is_empty(),
            "a module error is not an application-scoped node"
        );
    }

    #[test]
    fn broken_source_yields_an_empty_index_not_a_panic() {
        assert!(ddd_index("%%% not a design %%%").is_empty());
        assert!(ddd_index("").is_empty());
        // Parses, but declares no application: the graph would fall back to
        // the file stem, which a path-free index cannot know.
        assert!(ddd_index("import \"support.mox\";").is_empty());
    }

    #[test]
    fn a_standalone_dto_defines_its_boundary_name() {
        let source = concat!(
            "application Inline {\n",
            "    module m { dto CreateBookRequest { String title; } }\n",
            "}\n",
        );
        let index = ddd_index(source);
        let definition = index
            .definitions_of(kinds::DTO, &ids::dto_name("Inline.m", "CreateBookRequest"))
            .remove(0);
        assert_eq!(
            &source[definition.name_span.start..definition.name_span.end],
            "CreateBookRequest",
            "the definition span covers the boundary name"
        );
        assert!(
            !index
                .references
                .iter()
                .any(|reference| reference.context == ReferenceContext::DesignClass),
            "a standalone DTO names no domain class"
        );
    }

    #[test]
    fn a_projection_dto_defines_its_boundary_and_references_its_source() {
        let source = concat!(
            "application Inline {\n",
            "    module m { dto BookSummary from Book { title; } }\n",
            "}\n",
        );
        let index = ddd_index(source);
        let definition = index
            .definitions_of(kinds::DTO, &ids::dto_name("Inline.m", "BookSummary"))
            .remove(0);
        assert_eq!(
            &source[definition.name_span.start..definition.name_span.end],
            "BookSummary"
        );
        let reference = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::DesignClass)
            .expect("the projection's source class");
        assert_eq!(reference.name, "Book");
        assert_eq!(&source[reference.span.start..reference.span.end], "Book");
    }

    #[test]
    fn a_mirror_dto_names_its_source_class_and_defines_no_boundary_node() {
        let source = "application Inline { module m { dto User } }";
        let index = ddd_index(source);
        assert!(
            index
                .definitions_of(kinds::DTO, &ids::dto_name("Inline.m", "User"))
                .is_empty(),
            "a mirror's boundary name is its source class's node"
        );
        let reference = index
            .references
            .iter()
            .find(|reference| reference.context == ReferenceContext::DesignClass)
            .expect("the mirror's class");
        assert_eq!(reference.name, "User");
    }
}
