//! Data-backed delegations (pherolang#501): the `tenant` / `member of` /
//! `via` lowering and its checks (`E0753`–`E0762`), over inline `.mox`
//! actors blocks. Each negative case edits one line of a clean base model
//! and pins the one code it must raise.

use phero_driver::{compile_str, Compilation, DomainImports, Severity};

const BASE: &str = r#"package leave

class Organization {
    id String organizationId
}

class AdvisorFirm {
    id String advisorFirmId
}

enum AccessStatus {
    Invited = 0
    Active = 1
}

enum AdvisoryScope {
    ReadLeaveBalance = 0
}

class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
    AdvisoryScope[] scope { set }
    String[] notes
    AccessStatus accessStatus
    date expiresOn
}

class LeaveBalance {
    id String leaveBalanceId
    refers Organization[1] organization
    int days
}

class Unowned {
    id String unownedId
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor member of AdvisorFirm
    actor Junior extends Advisor
    capability ReadLeaveBalance on LeaveBalance
    capability ReadUnowned on Unowned

    grant Owner {
        permit ReadLeaveBalance
        permit ReadUnowned
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
            while (accessStatus == AccessStatus.Active && expiresOn >= today)
            scope scope
        permit ReadLeaveBalance
    }
}
"#;

fn compile(source: &str) -> Compilation {
    compile_str("leave.mox", source, &DomainImports::default())
}

/// `BASE` with `from` replaced by `to` (exactly once).
fn edited(from: &str, to: &str) -> String {
    assert_eq!(
        BASE.matches(from).count(),
        1,
        "edit anchor `{from}` must be unique"
    );
    BASE.replacen(from, to, 1)
}

fn errors(compilation: &Compilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

/// Asserts the compile fails with an error starting with `code`.
fn assert_code(source: &str, code: &str) {
    let compilation = compile(source);
    let errors = errors(&compilation);
    assert!(
        errors.iter().any(|message| message.starts_with(code)),
        "expected {code}, got {errors:#?}"
    );
    assert!(
        compilation.model.is_none(),
        "an error must discard the model"
    );
}

#[test]
fn the_base_model_lowers_the_via_clause_with_resolved_tenants() {
    let compilation = compile(BASE);
    assert!(
        errors(&compilation).is_empty(),
        "{:#?}",
        compilation.diagnostics
    );
    let model = compilation.model.expect("model");
    let block = &model.packages[0].actors[0];
    assert_eq!(
        block.tenant,
        Some(phero_ir::TypeRef::Class {
            package: "leave".into(),
            name: "Organization".into()
        })
    );
    assert!(block.actors[1].member_of.is_some());
    let via = block.delegations[0].via.as_ref().expect("via");
    assert_eq!(via.grantee, "advisorFirm");
    assert_eq!(via.grantor, "clientOrganization");
    assert_eq!(
        via.while_.as_deref(),
        Some("accessStatus == AccessStatus.Active && expiresOn >= today")
    );
    assert_eq!(via.scope.as_deref(), Some("scope"));
    assert_eq!(
        via.tenants,
        vec![phero_ir::TenantBinding {
            capability: "ReadLeaveBalance".into(),
            feature: "organization".into()
        }]
    );
}

#[test]
fn a_data_backed_delegation_may_target_a_human_actor_holding_nothing() {
    // The static rules (`to` is an agent already holding the permit) are
    // replaced by containment in the delegator's authority.
    let compilation = compile(BASE);
    assert!(
        errors(&compilation).is_empty(),
        "{:#?}",
        compilation.diagnostics
    );
    let source = edited("        permit ReadUnowned\n", "");
    let message = errors(&compile(&source.replace(
        "        permit ReadLeaveBalance\n    }\n}",
        "        permit ReadLeaveBalance\n        permit ReadUnowned\n    }\n}",
    )))
    .join("\n");
    assert!(
        message.contains("delegates `ReadUnowned` to actor `Owner`, which has no effective permit"),
        "{message}"
    );
}

#[test]
fn a_block_without_via_keeps_its_bytes() {
    let source = "package p\n\nclass T { id String id }\n\nactors A {\n    actor X\n    capability C on T\n    grant X { permit C }\n}\n";
    let model = compile(source).model.expect("model");
    let json = serde_json::to_string(&model.packages[0].actors[0]).expect("json");
    assert!(!json.contains("tenant") && !json.contains("memberOf") && !json.contains("via"));
}

#[test]
fn e0753_a_second_tenant() {
    assert_code(
        &edited(
            "    tenant Organization\n",
            "    tenant Organization\n    tenant AdvisorFirm\n",
        ),
        "E0753",
    );
}

#[test]
fn e0754_a_non_class_name() {
    assert_code(
        &edited("    tenant Organization\n", "    tenant AccessStatus\n"),
        "E0754",
    );
    assert_code(
        &edited(
            "actor Advisor member of AdvisorFirm",
            "actor Advisor member of AccessStatus",
        ),
        "E0754",
    );
    assert_code(&edited("via AdvisorAccess", "via AccessStatus"), "E0754");
}

#[test]
fn e0755_a_delegate_without_membership() {
    assert_code(
        &edited("actor Advisor member of AdvisorFirm", "actor Advisor"),
        "E0755",
    );
}

#[test]
fn membership_is_inherited_along_extends() {
    let compilation = compile(&edited("        to Advisor\n", "        to Junior\n"));
    assert!(
        errors(&compilation).is_empty(),
        "{:#?}",
        compilation.diagnostics
    );
}

#[test]
fn e0756_a_block_without_tenant() {
    assert_code(&edited("    tenant Organization\n", ""), "E0756");
}

#[test]
fn e0757_grantee_and_grantor_must_reference_the_right_classes() {
    assert_code(
        &edited("grantee advisorFirm", "grantee clientOrganization"),
        "E0757",
    );
    assert_code(
        &edited("grantor clientOrganization", "grantor advisorFirm"),
        "E0757",
    );
    assert_code(
        &edited("grantee advisorFirm", "grantee advisorFrim"),
        "E0757",
    );
    // A to-many reference is not a grantee.
    assert_code(
        &edited(
            "refers AdvisorFirm[1] advisorFirm",
            "refers AdvisorFirm[] advisorFirm",
        ),
        "E0757",
    );
}

#[test]
fn e0758_scope_must_be_a_many_valued_string_or_enum() {
    assert_code(&edited("scope scope", "scope accessStatus"), "E0758");
    assert_code(&edited("scope scope", "scope missing"), "E0758");
    // A String set is accepted without an enum check.
    let compilation = compile(&edited("scope scope", "scope notes"));
    assert!(
        errors(&compilation).is_empty(),
        "{:#?}",
        compilation.diagnostics
    );
}

#[test]
fn e0759_an_enum_scope_must_admit_every_delegated_capability() {
    let source = edited(
        "        permit ReadLeaveBalance\n    }\n}",
        "        permit ReadLeaveBalance\n        permit ReadUnowned\n    }\n}",
    );
    assert_code(&source, "E0759");
}

#[test]
fn e0760_data_backed_delegations_only_permit() {
    assert_code(
        &edited(
            "        permit ReadLeaveBalance\n    }\n}",
            "        permit ReadLeaveBalance\n        forbid ReadLeaveBalance\n    }\n}",
        ),
        "E0760",
    );
}

#[test]
fn e0761_a_delegated_class_needs_one_tenant_reference() {
    let source = edited("scope scope", "scope notes").replacen(
        "        permit ReadLeaveBalance\n    }\n}",
        "        permit ReadLeaveBalance\n        permit ReadUnowned\n    }\n}",
        1,
    );
    assert_code(&source, "E0761");
}

#[test]
fn e0762_the_grant_record_cannot_shadow_today() {
    assert_code(
        &edited(
            "    date expiresOn\n",
            "    date expiresOn\n    date today\n",
        ),
        "E0762",
    );
}

#[test]
fn the_while_condition_is_typed_over_the_grant_record_and_today() {
    let compilation = compile(&edited("expiresOn >= today", "today > 3"));
    let message = errors(&compilation).join("\n");
    assert!(
        message.contains(
            "E0337 invalid `while` condition: operator `>` requires numeric operands, found date and int"
        ),
        "{message}"
    );
    let compilation = compile(&edited("expiresOn >= today", "days > 0"));
    assert!(
        errors(&compilation)
            .iter()
            .any(|m| m.starts_with("E0337 invalid `while` condition")),
        "a resource feature is not in the grant record's scope"
    );
}

// --- the union: `member of` declared in another block ---------------------

/// `BASE`'s classes plus an inline block declaring the advisor's membership.
fn union_domain(advisor: &str) -> String {
    let classes = &BASE[..BASE.find("actors Leave").expect("actors block")];
    format!("{classes}actors Advisors {{\n    {advisor}\n}}\n")
}

/// An `.actor` file whose delegation targets `Advisor`, declared only in
/// the imported domain's inline block.
const UNION_ACTORS: &str = r#"import "leave.mox"

actors Leave {
    tenant Organization
    actor Owner
    capability ReadLeaveBalance on LeaveBalance

    grant Owner {
        permit ReadLeaveBalance
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
            while (accessStatus == AccessStatus.Active && expiresOn >= today)
            scope scope
        permit ReadLeaveBalance
    }
}
"#;

fn compile_union(advisor: &str, actors: &str) -> phero_driver::ActorCompilation {
    let domains = vec![("leave.mox".to_string(), union_domain(advisor))];
    phero_driver::compile_actors_str(
        "leave.actor",
        actors,
        &phero_driver::CompileInputs::from_domains(&domains),
    )
}

fn union_errors(compilation: &phero_driver::ActorCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.severity == Severity::Error)
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

#[test]
fn membership_declared_in_another_block_of_the_union_is_found() {
    let compilation = compile_union("actor Advisor member of AdvisorFirm", UNION_ACTORS);
    assert!(
        union_errors(&compilation).is_empty(),
        "{:#?}",
        compilation.diagnostics
    );
    let model = compilation.model.expect("actor model");
    let via = model.blocks[0].delegations[0].via.as_ref().expect("via");
    assert_eq!(
        via.tenants,
        vec![phero_ir::TenantBinding {
            capability: "ReadLeaveBalance".into(),
            feature: "organization".into()
        }]
    );
}

#[test]
fn an_inherited_membership_in_another_block_is_found() {
    let compilation = compile_union(
        "actor Firm member of AdvisorFirm\n    actor Advisor extends Firm",
        UNION_ACTORS,
    );
    assert!(
        union_errors(&compilation).is_empty(),
        "{:#?}",
        compilation.diagnostics
    );
}

#[test]
fn the_union_membership_types_the_grantee() {
    // The grantee is checked against the membership found in the other
    // block: `clientOrganization` refers to `Organization`, not `AdvisorFirm`.
    let actors = UNION_ACTORS.replacen("grantee advisorFirm", "grantee clientOrganization", 1);
    let compilation = compile_union("actor Advisor member of AdvisorFirm", &actors);
    let errors = union_errors(&compilation);
    assert!(
        errors.iter().any(|message| message.starts_with("E0757")),
        "expected E0757, got {errors:#?}"
    );
}

#[test]
fn e0755_when_no_block_of_the_union_declares_a_membership() {
    let compilation = compile_union("actor Advisor", UNION_ACTORS);
    let errors = union_errors(&compilation);
    let e0755: Vec<&String> = errors
        .iter()
        .filter(|message| message.starts_with("E0755"))
        .collect();
    assert_eq!(e0755.len(), 1, "exactly one E0755, got {errors:#?}");
    assert!(compilation.model.is_none());
}
