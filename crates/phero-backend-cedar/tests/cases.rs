//! The case layer (pherolang#468): `generate_cases` over the committed
//! case artifacts and their compiled actor policies. The `Cases` output is
//! byte-pinned for the lending conformance case, validated strictly by
//! `cedar-policy` together with the actor blocks' schema fragments, and
//! driven through the Authorizer for the support example.
//!
//! Regenerate with `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-backend-cedar --test cases`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityUid, PolicySet, Request, Schema, ValidationMode,
    Validator,
};
use phero_backend_cedar::{generate, generate_cases};
use phero_driver::{compile_actors_str, compile_str};
use phero_ir::cmmn::CmmnModel;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .canonicalize()
        .expect("workspace root")
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(workspace_root().join(relative))
        .unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

/// Compiles `<dir>/<name>.actor` against `<dir>/<name>.mox`, returning the
/// actor model and the domain model.
fn actor_pair(dir: &str, name: &str) -> (phero_ir::ActorModel, phero_ir::Model) {
    let domain = read(&format!("{dir}/{name}.mox"));
    let actors = compile_actors_str(
        &format!("{dir}/{name}.actor"),
        &read(&format!("{dir}/{name}.actor")),
        &phero_driver::CompileInputs::from_domains(&[(format!("{name}.mox"), domain.clone())]),
    );
    assert!(
        actors.diagnostics.is_empty(),
        "{name}.actor: {:?}",
        actors.diagnostics
    );
    let model = compile_str(
        &format!("{dir}/{name}.mox"),
        &domain,
        &phero_driver::DomainImports::default(),
    );
    (
        actors.model.expect("actor model"),
        model.model.expect("domain model"),
    )
}

/// The actor-block files plus the case-layer files for one pair.
fn generated(dir: &str, name: &str, cases: &str) -> BTreeMap<String, String> {
    let (actors, model) = actor_pair(dir, name);
    let cases = CmmnModel::from_json(&read(cases)).expect("case artifact");
    let mut files = generate(&actors, &model).expect("actor blocks");
    files.extend(generate_cases(&actors, &cases).expect("case layer"));
    files
}

/// Every `*.cedarschema.json` fragment merged into one schema, and the
/// `Cases.cedar` policy set, strictly validated against it.
fn cases_layer(files: &BTreeMap<String, String>) -> (PolicySet, Schema) {
    let mut merged = serde_json::Map::new();
    for (file, text) in files {
        if file.ends_with(".cedarschema.json") {
            let serde_json::Value::Object(fragment) =
                serde_json::from_str(text).expect("schema JSON")
            else {
                panic!("{file} is not an object");
            };
            merged.extend(fragment);
        }
    }
    let schema = Schema::from_json_value(serde_json::Value::Object(merged)).expect("schema loads");
    let text = &files["Cases.cedar"];
    let policies = PolicySet::from_str(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let result = Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict);
    assert!(
        result.validation_passed(),
        "strict validation: {:?}\n{text}",
        result
            .validation_errors()
            .map(|error| error.to_string())
            .collect::<Vec<_>>()
    );
    (policies, schema)
}

#[test]
fn lending_case_layer_matches_the_goldens_and_validates_strictly() {
    let files = generated(
        "tests/conformance/cmmn",
        "lending",
        "tests/conformance/cmmn/lending.cmmn.json",
    );
    cases_layer(&files);
    for name in ["Cases.cedar", "Cases.cedarschema.json"] {
        let golden = workspace_root().join("tests/conformance/cedar").join(name);
        let contents = &files[name];
        if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
            std::fs::write(&golden, contents).expect("write golden");
            eprintln!("updated {}", golden.display());
            continue;
        }
        let expected = std::fs::read_to_string(&golden).unwrap_or_else(|_| {
            panic!(
                "missing golden {}; regenerate with PHERO_UPDATE_FIXTURES=1",
                golden.display()
            )
        });
        assert_eq!(contents, &expected, "{name} drifted from its golden");
    }
}

#[test]
fn a_model_without_cases_generates_no_case_layer() {
    let (actors, _) = actor_pair("tests/conformance/cmmn", "lending");
    assert!(generate_cases(&actors, &CmmnModel::new())
        .expect("generate")
        .is_empty());
}

/// The support example: the actor blocks plus the case layer.
struct Support {
    policies: PolicySet,
    schema: Schema,
}

impl Support {
    fn new() -> Self {
        let files = generated(
            "examples/support",
            "support",
            "examples/artifacts/support.cmmn.json",
        );
        let (policies, schema) = cases_layer(&files);
        Self { policies, schema }
    }

    /// Authorizes `principal` doing `verb` on the case `RefundDesk` (`item`
    /// `None`) or on its plan item `item`.
    fn decide(
        &self,
        principal: &str,
        verb: &str,
        item: Option<&str>,
        context: serde_json::Value,
    ) -> Decision {
        let (kind, id) = principal.rsplit_once("::").expect("qualified principal");
        let mut entities = vec![
            serde_json::json!({"uid": {"type": kind, "id": id}, "attrs": {}, "parents": []}),
            serde_json::json!({
                "uid": {"type": "Cases::Case", "id": "c1"},
                "attrs": {"definition": "RefundDesk"},
                "parents": []
            }),
        ];
        let resource = match item {
            Some(name) => {
                entities.push(serde_json::json!({
                    "uid": {"type": "Cases::PlanItem", "id": name},
                    "attrs": {"definition": "RefundDesk", "name": name, "kind": "task"},
                    "parents": [{"type": "Cases::Case", "id": "c1"}]
                }));
                format!("Cases::PlanItem::\"{name}\"")
            }
            None => "Cases::Case::\"c1\"".to_string(),
        };
        let entities =
            Entities::from_json_value(serde_json::Value::Array(entities), Some(&self.schema))
                .expect("entities validate");
        let action = EntityUid::from_str(&format!("Cases::Action::\"{verb}\"")).expect("uid");
        let request = match Request::new(
            EntityUid::from_str(&format!("{kind}::\"{id}\"")).expect("uid"),
            action.clone(),
            EntityUid::from_str(&resource).expect("uid"),
            Context::from_json_value(context, Some((&self.schema, &action)))
                .expect("context validates"),
            Some(&self.schema),
        ) {
            Ok(request) => request,
            // A principal type no policy names is outside the verb's
            // `principalTypes`, so strict request validation refuses it
            // before evaluation — a denial by construction. Any other
            // request error is a real failure.
            Err(error) if format!("{error:?}").starts_with("InvalidPrincipalType") => {
                return Decision::Deny;
            }
            Err(error) => panic!("request validates: {error:?}"),
        };
        let response = Authorizer::new().is_authorized(&request, &self.policies, &entities);
        assert!(
            response.diagnostics().errors().next().is_none(),
            "evaluation errors: {:?}",
            response.diagnostics().errors().collect::<Vec<_>>()
        );
        response.decision()
    }
}

fn performed(capabilities: &[&str]) -> serde_json::Value {
    serde_json::json!({"performed": capabilities})
}

#[test]
fn start_case_is_permitted_to_the_requires_holder_only() {
    let support = Support::new();
    // RefundDesk `requires: RaiseRefund`; Agent (and Manager, extending
    // it) hold it, Customer and Finance do not.
    for principal in ["Support::Agent::a", "Support::Manager::m"] {
        assert_eq!(
            support.decide(principal, "StartCase", None, performed(&[])),
            Decision::Allow,
            "{principal}"
        );
    }
    for principal in ["Support::Customer::c", "Support::Finance::f"] {
        assert_eq!(
            support.decide(principal, "StartCase", None, performed(&[])),
            Decision::Deny,
            "{principal}"
        );
    }
    // never_both { RaiseRefund, ApproveRefund }: a principal who already
    // approved may not start the refund desk.
    assert_eq!(
        support.decide(
            "Support::Agent::a",
            "StartCase",
            None,
            performed(&["ApproveRefund"])
        ),
        Decision::Deny
    );
}

#[test]
fn human_tasks_go_to_their_performer_and_never_both_forbids_the_other_side() {
    let support = Support::new();
    // ApproveRefund: performer finance (Finance) and requires ApproveRefund.
    assert_eq!(
        support.decide(
            "Support::Finance::f",
            "ClaimTask",
            Some("ApproveRefund"),
            performed(&[])
        ),
        Decision::Allow
    );
    assert_eq!(
        support.decide(
            "Support::Finance::f",
            "ClaimTask",
            Some("ApproveRefund"),
            performed(&["RaiseRefund"])
        ),
        Decision::Deny,
        "the principal who raised the refund may not approve it"
    );
    assert_eq!(
        support.decide(
            "Support::Agent::a",
            "ClaimTask",
            Some("ApproveRefund"),
            performed(&[])
        ),
        Decision::Deny,
        "the triage agent is not the performer"
    );
    // ReviewTicket: performer triage (Agent, inherited by Manager).
    assert_eq!(
        support.decide(
            "Support::Agent::a",
            "CompleteTask",
            Some("ReviewTicket"),
            performed(&[])
        ),
        Decision::Allow
    );
    assert_eq!(
        support.decide(
            "Support::Finance::f",
            "CompleteTask",
            Some("ReviewTicket"),
            performed(&[])
        ),
        Decision::Deny
    );
    // Escalate is discretionary: its performer (Manager) plans it.
    assert_eq!(
        support.decide(
            "Support::Manager::m",
            "PlanItem",
            Some("Escalate"),
            performed(&[])
        ),
        Decision::Allow
    );
}

#[test]
fn the_system_completes_automated_work_and_roles_read_the_case() {
    let support = Support::new();
    for item in ["AssessRefund", "AssessAuthority", "RefundSettled"] {
        assert_eq!(
            support.decide(
                "Cases::System::engine",
                "CompleteTask",
                Some(item),
                performed(&[])
            ),
            Decision::Allow,
            "{item}"
        );
    }
    assert_eq!(
        support.decide(
            "Cases::System::engine",
            "CompleteTask",
            Some("ReviewTicket"),
            performed(&[])
        ),
        Decision::Deny,
        "human work is not the engine's"
    );
    assert_eq!(
        support.decide(
            "Support::Finance::f",
            "ReadCase",
            None,
            serde_json::json!({})
        ),
        Decision::Allow
    );
    assert_eq!(
        support.decide(
            "Support::Customer::c",
            "ReadCase",
            None,
            serde_json::json!({})
        ),
        Decision::Deny,
        "Customer binds no role"
    );
}
