//! `without <component>` in a deployment (pherolang#538): the component and
//! its connections are left out of that deployment only. The artifact names
//! it, profile lines about it do not apply, and a kept component that
//! connects to it is a warning.

use phero_driver::{compile_deploy_str, CompileInputs, DeployCompilation};
use phero_ir::deploy::DeployModel;

/// The issue's application and profile, with `defaults` and `policies`
/// spliced into the profile and `production` into the second deployment.
fn source(defaults: &str, policies: &str, production: &str) -> String {
    format!(
        r#"application SupportDesk {{
    component tickets: api {{}}
    component billing: api {{}}
    component surveys: api {{}}
    component gateway: api {{}}
    connects gateway -> tickets
    connects gateway -> billing
    connects gateway -> surveys
}}

profile edge {{
    target: cloudflareWorkers
    defaults {{
        gateway.runtime: worker
        {defaults}
    }}
    mappings {{ api -> cloudflare.workers }}
    {policies}
}}

deployment development for SupportDesk {{
    use edge
}}

deployment production for SupportDesk {{
    use edge
    {production}
}}
"#
    )
}

fn compile(source: &str) -> DeployCompilation {
    compile_deploy_str("support.deploy", source, &CompileInputs::new())
}

fn messages(compilation: &DeployCompilation) -> Vec<&str> {
    compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.as_str())
        .collect()
}

const WARNING: &str =
    "E0722 component 'gateway' connects to 'surveys', which deployment 'production' leaves out";

#[test]
fn the_artifact_names_the_component_left_out_of_one_deployment() {
    let compilation = compile(&source("", "", "without surveys"));
    assert_eq!(messages(&compilation), [WARNING]);
    let model = compilation.model.expect("a warning keeps the artifact");
    assert!(model.deployments[0].without.is_empty());
    assert_eq!(model.deployments[1].without, ["surveys"]);
    // The architecture is shared: it still declares everything.
    assert_eq!(model.applications[0].components.len(), 4);
    assert_eq!(model.applications[0].connections.len(), 3);

    let json = model.to_json().expect("serialize");
    assert_eq!(json.matches("\"without\"").count(), 1, "{json}");
    assert_eq!(DeployModel::from_json(&json).expect("round trip"), model);
}

#[test]
fn a_misspelt_name_is_an_error_with_a_suggestion() {
    let compilation = compile(&source("", "", "without survey"));
    assert_eq!(
        messages(&compilation),
        [
            "E0709 deployment 'production' leaves out unknown component 'survey' — application \
          'SupportDesk' has no such component"
        ]
    );
    let (_, diagnostic) = &compilation.diagnostics[0];
    let help = diagnostic.help.as_deref().unwrap_or_default();
    assert!(help.contains("did you mean 'surveys'?"), "{help}");
    assert!(compilation.model.is_none());
}

#[test]
fn a_name_is_left_out_once() {
    let compilation = compile(&source(
        "",
        "",
        "without surveys, gateway\n    without surveys",
    ));
    assert_eq!(
        messages(&compilation),
        ["E0705 deployment 'production' leaves out 'surveys' twice"]
    );
}

#[test]
fn profile_lines_about_a_component_left_out_do_not_apply() {
    // `surveys.replicas >= 2` holds in `development` only through the
    // default; `production` does not evaluate it at all.
    let compilation = compile(&source(
        "surveys.replicas: 2",
        "require (surveys.replicas >= 2 && gateway.runtime == \"worker\")",
        "without surveys",
    ));
    assert_eq!(messages(&compilation), [WARNING]);
    assert!(compilation.model.is_some());

    // The same policy still binds the deployment that runs the component.
    let compilation = compile(&source(
        "surveys.replicas: 1",
        "require (surveys.replicas >= 2)",
        "without surveys",
    ));
    let messages = messages(&compilation);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages[0].starts_with("E0721 policy violated in deployment 'development'"),
        "{messages:?}"
    );
    assert_eq!(messages[1], WARNING);
}

#[test]
fn a_policy_about_a_component_left_out_is_still_typed() {
    let compilation = compile(&source(
        "",
        "require (surveys.nope >= 2)",
        "without surveys",
    ));
    let typed: Vec<&str> = messages(&compilation)
        .into_iter()
        .filter(|message| message.contains("nope"))
        .collect();
    assert_eq!(typed.len(), 2, "one per deployment: {typed:?}");
}

#[test]
fn an_override_of_a_component_left_out_is_an_error() {
    let compilation = compile(&source(
        "",
        "",
        "without surveys\n    configure { surveys.replicas: 2 }",
    ));
    assert_eq!(
        messages(&compilation),
        [
            WARNING,
            "E0723 override of deployment 'production' sets 'surveys.replicas', but the \
             deployment leaves out 'surveys'"
        ]
    );
    assert!(compilation.model.is_none());
}

/// Leaving out both ends, or the end the connection starts at, breaks
/// nothing that is deployed.
#[test]
fn only_a_kept_component_that_loses_a_target_warns() {
    for clause in ["without surveys, gateway", "without gateway"] {
        let compilation = compile(&source("", "", clause));
        assert_eq!(messages(&compilation), [] as [&str; 0], "{clause}");
        assert!(compilation.model.is_some());
    }
}

/// The target's rules read only what the deployment runs.
#[test]
fn a_component_the_target_cannot_host_can_be_left_out() {
    let source = |clause: &str| {
        format!(
            "application Desk {{\n    component api: api {{}}\n    component index: worker {{}}\n}}\n\n\
             profile edge {{\n    target: cloudflareWorkers\n}}\n\n\
             deployment live for Desk {{\n    use edge\n    {clause}\n}}\n"
        )
    };
    let refused = compile(&source(""));
    assert!(messages(&refused)[0].starts_with("E0713"), "{refused:?}");
    let accepted = compile(&source("without index"));
    assert_eq!(messages(&accepted), [] as [&str; 0]);
}
