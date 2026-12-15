//! Data-backed delegation (pherolang#501), end to end: an inline `.mox`
//! actors block with a `via` delegation compiles through the driver,
//! generates Cedar that passes `cedar-policy` strict validation, and
//! authorizes schema-validated requests by the host-supplied grant record
//! (docs/CEDAR.md, data-backed delegations).

use std::collections::BTreeMap;
use std::str::FromStr;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityUid, PolicySet, Request, Schema, ValidationMode,
    Validator,
};
use phero_backend_cedar::generate_for_model;
use phero_driver::compile_str;

const LEAVE: &str = r#"package leave

class Organization {
    String organizationId
}

class AdvisorFirm {
    String advisorFirmId
}

enum AccessStatus { Invited = 0 Active = 1 Revoked = 2 }

enum AdvisoryScope { ReadLeaveBalance = 0 ReadLeaveRequest = 1 }

class AdvisorAccess {
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
    AdvisoryScope[] scope { set }
    AccessStatus accessStatus
    date expiresOn
}

class LeaveBalance {
    refers Organization[1] organization
    int days
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor member of AdvisorFirm
    actor SeniorAdvisor extends Advisor
    purpose AdvisoryServices
    capability ReadLeaveBalance on LeaveBalance
    capability EditLeaveBalance on LeaveBalance

    grant Owner {
        permit ReadLeaveBalance
        permit EditLeaveBalance
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        purpose AdvisoryServices
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
            while (accessStatus == AccessStatus.Active && expiresOn >= today)
            scope scope
        permit ReadLeaveBalance when (days >= 0)
    }
}
"#;

fn generated(source: &str) -> BTreeMap<String, String> {
    let compilation = compile_str("leave.mox", source, &phero_driver::DomainImports::default());
    assert!(
        compilation
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity == phero_driver::Severity::Warning),
        "fixture must compile without errors: {:?}",
        compilation.diagnostics
    );
    generate_for_model(&compilation.model.expect("model lowered")).expect("generate cedar")
}

struct Block {
    policies: PolicySet,
    schema: Schema,
}

fn block() -> Block {
    block_from(&generated(LEAVE))
}

fn block_from(files: &BTreeMap<String, String>) -> Block {
    let text = &files["Leave.cedar"];
    let policies = PolicySet::from_str(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let schema = Schema::from_json_str(&files["Leave.cedarschema.json"]).expect("schema loads");
    let result = Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict);
    assert!(
        result.validation_passed(),
        "strict validation: {:?}\n{text}",
        result
            .validation_errors()
            .map(|error| error.to_string())
            .collect::<Vec<_>>()
    );
    Block { policies, schema }
}

fn datetime(text: &str) -> serde_json::Value {
    serde_json::json!({"__extn": {"fn": "datetime", "arg": text}})
}

/// A grant record for firm `F1` and org `C1`, active until 2027-01-31.
fn grant() -> serde_json::Value {
    serde_json::json!({
        "advisorFirm": "F1",
        "clientOrganization": "C1",
        "scope": ["ReadLeaveBalance"],
        "accessStatus": "Active",
        "expiresOn": datetime("2027-01-31"),
    })
}

impl Block {
    /// Authorizes `principal` (with `principal_attrs`) doing `action` on a
    /// leave balance owned by `org`, with `context` validated against the
    /// schema.
    fn decide(
        &self,
        principal: (&str, serde_json::Value),
        action: &str,
        org: &str,
        context: serde_json::Value,
    ) -> Decision {
        let entities = Entities::from_json_value(
            serde_json::json!([
                {
                    "uid": {"type": principal.0, "id": "p1"},
                    "attrs": principal.1,
                    "parents": []
                },
                {
                    "uid": {"type": "Leave::LeaveBalance", "id": "r1"},
                    "attrs": {"days": 3, "organization": org},
                    "parents": []
                }
            ]),
            Some(&self.schema),
        )
        .expect("entities validate");
        let action_uid =
            EntityUid::from_str(&format!("Leave::Action::\"{action}\"")).expect("action uid");
        let request = Request::new(
            EntityUid::from_str(&format!("{}::\"p1\"", principal.0)).expect("uid"),
            action_uid.clone(),
            EntityUid::from_str("Leave::LeaveBalance::\"r1\"").expect("uid"),
            Context::from_json_value(context, Some((&self.schema, &action_uid)))
                .expect("context validates"),
            Some(&self.schema),
        )
        .expect("request validates");
        let response = Authorizer::new().is_authorized(&request, &self.policies, &entities);
        assert!(
            response.diagnostics().errors().next().is_none(),
            "evaluation errors: {:?}",
            response.diagnostics().errors().collect::<Vec<_>>()
        );
        response.decision()
    }

    fn advisor_reads(
        &self,
        actor: &str,
        firm: &str,
        org: &str,
        grant: serde_json::Value,
    ) -> Decision {
        let mut delegations = serde_json::Map::new();
        if !grant.is_null() {
            delegations.insert("AdvisorRead".to_string(), grant);
        }
        self.decide(
            (actor, serde_json::json!({"member": firm})),
            "ReadLeaveBalance",
            org,
            serde_json::json!({"delegations": delegations, "today": datetime("2026-12-15")}),
        )
    }
}

#[test]
fn an_active_matching_grant_allows_the_advisor_to_read() {
    let block = block();
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F1", "C1", grant()),
        Decision::Allow
    );
    // `extends` confers the delegate's authority on descendants.
    assert_eq!(
        block.advisor_reads("Leave::SeniorAdvisor", "F1", "C1", grant()),
        Decision::Allow
    );
}

#[test]
fn no_grant_record_denies() {
    assert_eq!(
        block().advisor_reads("Leave::Advisor", "F1", "C1", serde_json::Value::Null),
        Decision::Deny
    );
}

#[test]
fn a_grant_for_another_firm_or_another_org_denies() {
    let block = block();
    // The host handed over a grant that does not bind this principal's
    // firm, or this resource's tenant: the policy re-checks both sides.
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F2", "C1", grant()),
        Decision::Deny
    );
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F1", "C2", grant()),
        Decision::Deny
    );
}

#[test]
fn the_while_condition_and_the_scope_gate_the_grant() {
    let block = block();
    let mut revoked = grant();
    revoked["accessStatus"] = "Revoked".into();
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F1", "C1", revoked),
        Decision::Deny
    );
    let mut expired = grant();
    expired["expiresOn"] = datetime("2026-12-14");
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F1", "C1", expired),
        Decision::Deny
    );
    let mut unscoped = grant();
    unscoped["scope"] = serde_json::json!(["ReadLeaveRequest"]);
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F1", "C1", unscoped),
        Decision::Deny
    );
}

#[test]
fn only_delegated_capabilities_travel() {
    // `EditLeaveBalance` is the owner's, never delegated: the advisor's
    // request is not even a valid principal for the action.
    let block = block();
    let schema_rejects = Context::from_json_value(
        serde_json::json!({}),
        Some((
            &block.schema,
            &EntityUid::from_str("Leave::Action::\"EditLeaveBalance\"").expect("uid"),
        )),
    )
    .is_ok()
        && Request::new(
            EntityUid::from_str("Leave::Advisor::\"p1\"").expect("uid"),
            EntityUid::from_str("Leave::Action::\"EditLeaveBalance\"").expect("uid"),
            EntityUid::from_str("Leave::LeaveBalance::\"r1\"").expect("uid"),
            Context::empty(),
            Some(&block.schema),
        )
        .is_err();
    assert!(
        schema_rejects,
        "advisor must not be a principal of EditLeaveBalance"
    );
}

#[test]
fn the_owner_needs_no_delegation_context() {
    // `delegations` and `today` are optional: the owner's request carries
    // neither, and its own grant still applies.
    assert_eq!(
        block().decide(
            ("Leave::Owner", serde_json::json!({})),
            "ReadLeaveBalance",
            "C1",
            serde_json::json!({}),
        ),
        Decision::Allow
    );
}

#[test]
fn a_request_without_today_or_delegations_fails_closed() {
    let block = block();
    let advisor = ("Leave::Advisor", serde_json::json!({"member": "F1"}));
    // A matching grant, but no `today`: the `while` cannot hold.
    assert_eq!(
        block.decide(
            advisor.clone(),
            "ReadLeaveBalance",
            "C1",
            serde_json::json!({"delegations": {"AdvisorRead": grant()}}),
        ),
        Decision::Deny
    );
    // No `delegations` at all.
    assert_eq!(
        block.decide(
            advisor,
            "ReadLeaveBalance",
            "C1",
            serde_json::json!({"today": datetime("2026-12-15")}),
        ),
        Decision::Deny
    );
}

// --- `member of` declared in another block --------------------------------

/// `LEAVE`'s classes plus an inline block that declares the advisor's
/// membership; the `.actor` file's `Leave` block only re-declares the actor.
fn union_generated(leave_actors: &str) -> anyhow::Result<BTreeMap<String, String>> {
    let classes = &LEAVE[..LEAVE.find("actors Leave").expect("actors block")];
    let domain =
        format!("{classes}actors Advisors {{\n    actor Advisor member of AdvisorFirm\n}}\n");
    let domains = vec![("leave.mox".to_string(), domain.clone())];
    let inputs = phero_driver::CompileInputs::from_domains(&domains);
    let compilation = phero_driver::compile_actors_str("leave.actor", leave_actors, &inputs);
    assert!(
        compilation
            .diagnostics
            .iter()
            .all(|(_, diagnostic)| diagnostic.severity == phero_driver::Severity::Warning),
        "fixture must compile without errors: {:?}",
        compilation.diagnostics
    );
    let model = compile_str(
        "leave.mox",
        &domain,
        &phero_driver::DomainImports::default(),
    )
    .model
    .expect("domain lowers");
    phero_backend_cedar::generate(&compilation.model.expect("actor model"), &model)
}

const UNION_LEAVE: &str = r#"import "leave.mox"

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor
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

#[test]
fn a_membership_declared_in_another_block_carries_into_the_schema() {
    let files = union_generated(UNION_LEAVE).expect("generate cedar");
    let block = block_from(&files);
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F1", "C1", grant()),
        Decision::Allow
    );
    assert_eq!(
        block.advisor_reads("Leave::Advisor", "F2", "C1", grant()),
        Decision::Deny
    );
}

#[test]
fn a_delegate_missing_from_the_block_is_a_named_rejection() {
    let actors = UNION_LEAVE.replacen("    actor Advisor\n", "", 1);
    let error = union_generated(&actors).expect_err("the delegate has no Leave entity type");
    let message = error.to_string();
    assert!(
        message.contains("delegation `AdvisorRead`") && message.contains("`Advisor`"),
        "{message}"
    );
}
