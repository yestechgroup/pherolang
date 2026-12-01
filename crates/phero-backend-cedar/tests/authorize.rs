//! End-to-end authorization tests: inline `.mox` models with actors blocks
//! compile through the driver, generate Cedar, pass `cedar-policy` strict
//! validation, and authorize schema-validated requests to the expected
//! decision. Each test pins one lowering contract with an allow and a deny
//! (docs/CEDAR.md).

use std::collections::BTreeMap;
use std::str::FromStr;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityUid, PolicySet, Request, Schema, ValidationMode,
    Validator,
};
use phero_backend_cedar::generate_for_model;
use phero_driver::compile_str;

/// Compiles `source` without errors and returns its generated Cedar files.
/// Warnings are allowed: a deliberate forbid-over-permit fixture warns.
fn generated(source: &str) -> BTreeMap<String, String> {
    let compilation = compile_str(
        "authorize.mox",
        source,
        &phero_driver::DomainImports::default(),
    );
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

/// A generated block: its policies and schema, strictly validated.
struct Block {
    policies: PolicySet,
    schema: Schema,
}

fn block(source: &str, name: &str) -> Block {
    let files = generated(source);
    let text = &files[&format!("{name}.cedar")];
    let policies = PolicySet::from_str(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let schema =
        Schema::from_json_str(&files[&format!("{name}.cedarschema.json")]).expect("schema loads");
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

impl Block {
    /// Authorizes `principal` doing `action` on `resource` (with `attrs`),
    /// with the request and entities validated against the schema.
    fn decide(
        &self,
        principal: (&str, &str),
        action: &str,
        resource: (&str, serde_json::Value),
        context: serde_json::Value,
    ) -> Decision {
        let namespace = principal.0.split("::").next().expect("namespace");
        let entities = Entities::from_json_value(
            serde_json::json!([
                {
                    "uid": {"type": principal.0, "id": principal.1},
                    "attrs": {},
                    "parents": []
                },
                {
                    "uid": {"type": resource.0, "id": "r1"},
                    "attrs": resource.1,
                    "parents": []
                }
            ]),
            Some(&self.schema),
        )
        .expect("entities validate");
        let request = Request::new(
            EntityUid::from_str(&format!("{}::\"{}\"", principal.0, principal.1)).expect("uid"),
            EntityUid::from_str(&format!("{namespace}::Action::\"{action}\"")).expect("uid"),
            EntityUid::from_str(&format!("{}::\"r1\"", resource.0)).expect("uid"),
            Context::from_json_value(
                context,
                Some((&self.schema, &action_uid(namespace, action))),
            )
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
}

fn action_uid(namespace: &str, action: &str) -> EntityUid {
    EntityUid::from_str(&format!("{namespace}::Action::\"{action}\"")).expect("uid")
}

const SESSION_KINDS: &str = r#"package payroll

class PayRun {
    id String id
    boolean draft
}

actors Payroll {
    actor Finance
    agent Helper extends Finance
    capability SubmitPayRun on PayRun
    capability IngestHours on PayRun

    grant Finance {
        permit human SubmitPayRun when (draft)
        permit IngestHours
        forbid agent IngestHours
    }
}
"#;

#[test]
fn a_human_only_grant_allows_human_sessions_and_denies_agent_sessions() {
    let block = block(SESSION_KINDS, "Payroll");
    let run = || {
        (
            "Payroll::PayRun",
            serde_json::json!({"id": "p1", "draft": true}),
        )
    };
    let human = serde_json::json!({"sessionKind": "human"});
    let agent = serde_json::json!({"sessionKind": "agent"});
    assert_eq!(
        block.decide(
            ("Payroll::Finance", "f"),
            "SubmitPayRun",
            run(),
            human.clone()
        ),
        Decision::Allow
    );
    assert_eq!(
        block.decide(
            ("Payroll::Finance", "f"),
            "SubmitPayRun",
            run(),
            agent.clone()
        ),
        Decision::Deny,
        "a human-only permit must not reach an agent session"
    );
    // The entry's own condition still applies inside the human gate.
    assert_eq!(
        block.decide(
            ("Payroll::Finance", "f"),
            "SubmitPayRun",
            (
                "Payroll::PayRun",
                serde_json::json!({"id": "p1", "draft": false})
            ),
            human.clone()
        ),
        Decision::Deny
    );
    // An agent-only forbid blocks agent sessions and leaves human ones be.
    assert_eq!(
        block.decide(("Payroll::Helper", "h"), "IngestHours", run(), human),
        Decision::Allow
    );
    assert_eq!(
        block.decide(("Payroll::Helper", "h"), "IngestHours", run(), agent),
        Decision::Deny
    );
}

const DECIMALS: &str = r#"package lending

class Loan {
    id String id
    double rate
    int principalCents
}

actors Lending {
    actor Officer
    capability ApproveLoan on Loan

    grant Officer {
        permit ApproveLoan when (rate <= 0.0725 && rate > 0.0 && principalCents < 100000)
    }
}
"#;

/// A Cedar `decimal` entity attribute in the JSON entity format.
fn decimal(text: &str) -> serde_json::Value {
    serde_json::json!({"__extn": {"fn": "decimal", "arg": text}})
}

#[test]
fn a_decimal_condition_validates_strictly_and_authorizes_by_value() {
    // pherolang#470: a stored `double` attribute is a Cedar `decimal`
    // extension attribute, and the condition compares through its methods.
    let block = block(DECIMALS, "Lending");
    let loan = |rate: &str, cents: i64| {
        (
            "Lending::Loan",
            serde_json::json!({"id": "l1", "rate": decimal(rate), "principalCents": cents}),
        )
    };
    let none = serde_json::json!({});
    assert_eq!(
        block.decide(
            ("Lending::Officer", "o"),
            "ApproveLoan",
            loan("0.0725", 5000),
            none.clone()
        ),
        Decision::Allow,
        "the bound itself is inside `<=`"
    );
    assert_eq!(
        block.decide(
            ("Lending::Officer", "o"),
            "ApproveLoan",
            loan("0.0726", 5000),
            none.clone()
        ),
        Decision::Deny
    );
    assert_eq!(
        block.decide(
            ("Lending::Officer", "o"),
            "ApproveLoan",
            loan("0.0", 5000),
            none
        ),
        Decision::Deny,
        "`rate > 0.0` is strict"
    );
}
