//! `pherolang` CLI tests: deploy.

use std::path::PathBuf;

use crate::support::*;

// --- `.deploy` deployment files ------------------------------------------------

const DEPLOY_DOMAIN: &str = "package demo\n\nclass Book { String title }\n";

const DEPLOY_DESIGN: &str = "import \"deploy-domain.mox\";\n\napplication Library {\n    module media {\n        entity Book repository BookRepository {\n            findById;\n        }\n    }\n}\n";

const DEPLOY_FLOW: &str = "view \"Home\" { component \"list\" { type: list; data: Book; } }\n";

const GOOD_DEPLOY: &str = r#"import "deploy-design.ddd"
import "deploy-flow.ifml"

application Svc {
    component lending: api {
        design "deploy-design.ddd#media"
    }
    component web: frontend {
        flow "deploy-flow.ifml"
    }
    component db: database {
        engine: postgres
    }
    connects web -> lending
    connects lending -> db
}

profile prod {
    target: kubernetes
    defaults {
        lending.replicas: 2
    }
    require (lending.replicas >= 2)
}

deployment dev for Svc {
    use prod
}
"#;

const BROKEN_DEPLOY: &str = r#"import "deploy-design.ddd"

application Svc {
    component search: worker {}
}

profile edge {
    target: cloudflareWorkers
}

deployment prod for Svc {
    use edge
}
"#;

fn verify_deploy_artifact(json: &str) {
    let deploy_model =
        phero_ir::deploy::DeployModel::from_json(json).expect("file is DeployModel JSON");
    assert_eq!(
        deploy_model.format_version,
        phero_ir::deploy::DEPLOY_MODEL_FORMAT_VERSION
    );
    assert_eq!(deploy_model.applications.len(), 1);
    assert_eq!(deploy_model.profiles.len(), 1);
    assert_eq!(deploy_model.deployments.len(), 1);
}

fn deploy() -> SurfaceCase {
    SurfaceCase {
        prereqs: &[
            ("deploy-domain.mox", DEPLOY_DOMAIN),
            ("deploy-design.ddd", DEPLOY_DESIGN),
            ("deploy-flow.ifml", DEPLOY_FLOW),
        ],
        good_name: "svc.deploy",
        good_source: GOOD_DEPLOY,
        canonical_fixture: None,
        // The original deploy check-succeeds test does not pin empty stderr.
        assert_stderr_empty: false,
        broken_name: "broken.deploy",
        broken_source: BROKEN_DEPLOY,
        broken_fragments: &[(
            "component 'search' requires capability 'longRunningProcess', which target \
             'cloudflareWorkers' does not provide",
            "stderr was: ",
        )],
        broken_path_fragment: "broken.deploy",
        broken_path_noun: "deploy file",
        dangling: None,
        artifact: Some(ArtifactCase {
            out_name: "svc.deploy.json",
            read_message: "read deploy IR output",
            verify: verify_deploy_artifact,
        }),
        fmt: Some(FmtCase {
            // No messy source: the canonical good fixture is the fmt input.
            messy: None,
            messy_name: "svc.deploy",
            write_prereqs: true,
            prefix: None,
            suffix: None,
            pins_stderr_on_first_fmt: false,
            read_message: "read formatted deploy",
            fixpoint: FixpointAssert::ContentEq("formatting must be a fixpoint; stderr: "),
        }),
    }
}

#[test]
fn check_succeeds_on_deploy_pair() {
    check_succeeds(&deploy(), InputSource::ScratchGood);
}

/// The nested-flow guard for the driver's deploy gather: the deploy
/// imports a flow whose own imports import a pattern module — depth-2
/// flow nesting, resolved through the gatherer's identity→key map. Without
/// that map a flow's nested imports resolve against the process CWD and
/// the flow "does not compile".
#[test]
fn check_succeeds_on_a_deploy_with_a_nested_flow_import() {
    write_source("deploy-domain.mox", DEPLOY_DOMAIN);
    write_source("deploy-design.ddd", DEPLOY_DESIGN);
    write_source(
        "pattern.ifml",
        "module \"Pager\" {\n    input { pageSize: Int = 25 }\n    output { total: Int }\n\n    component \"pager\" {\n        type: list;\n        data: Item;\n    }\n}\n",
    );
    write_source(
        "flow.ifml",
        "import \"pattern.ifml\";\n\nview \"Home\" {\n    use \"Pager\" as pager { pageSize: 10; };\n\n    component \"list\" {\n        type: list;\n        data: Book;\n    }\n}\n",
    );
    let deploy = write_source(
        "nested.deploy",
        "import \"deploy-design.ddd\"\nimport \"flow.ifml\"\n\napplication Svc {\n    component lending: api {\n        design \"deploy-design.ddd#media\"\n    }\n    component web: frontend {\n        flow \"flow.ifml\"\n    }\n    component db: database {\n        engine: postgres\n    }\n    connects web -> lending\n    connects lending -> db\n}\n\nprofile prod {\n    target: kubernetes\n    defaults {\n        lending.replicas: 2\n    }\n    require (lending.replicas >= 2)\n}\n\ndeployment dev for Svc {\n    use prod\n}\n",
    );
    let output = pherolang()
        .args(["check", deploy.to_str().unwrap()])
        .output()
        .expect("run pherolang check");
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("OK {}\n", deploy.display())
    );
}

#[test]
fn check_fails_on_broken_deploy_with_capability_error() {
    check_fails_on_broken(&deploy());
}

#[test]
fn ir_deploy_file_writes_deploy_model_artifact() {
    ir_writes_artifact(&deploy(), InputSource::ScratchGood);
}

#[test]
fn fmt_deploy_is_a_fixpoint_on_the_fixture() {
    fmt_rewrites_in_place_and_check_then_passes(&deploy());
}

/// SK3 characterization: a missing `.ifml` flow import is the pinned
/// driver message, byte for byte.
#[test]
fn missing_deploy_import_error_text_is_pinned() {
    let path = write_source(
        "exact-missing.deploy",
        "import \"missing-flow.ifml\"\n\napplication Svc {\n    component web: frontend {}\n}\n",
    );
    let output = pherolang()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("run pherolang check");
    assert_eq!(output.status.code(), Some(1));
    let expected = format!(
        "error: cannot read imported file {} (imported by {})\n",
        scratch_dir().join("missing-flow.ifml").display(),
        path.display()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr).as_ref(), expected);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

// --- an imported design carries its machine files (pherolang#460) -----------

const SHOP_MOX: &str = "package nz.example.shop\nenum OrderStatusKind {\n    Pending = 0\n    Shipped = 1\n}\nclass Order {\n    id readonly String orderId\n    OrderStatusKind orderStatus\n}\n";

const SHOP_MACHINE: &str = "import { createMachine } from 'xstate';\nexport const orderMachine = createMachine({\n  id: 'order',\n  initial: 'Pending',\n  states: {\n    Pending: { on: { Ship: 'Shipped' } },\n    Shipped: { type: 'final' },\n  },\n});\n";

const SHOP_DDD: &str = "import \"shop.mox\";\n\napplication Shop {\n    base nz.example.shop\n    module orders {\n        service OrderService {\n            inject OrderRepository;\n            ship => OrderRepository.save transition OrderStatusKind.Ship when (orderStatus == Pending);\n        }\n        entity Order scaffold repository OrderRepository {\n            findById;\n            save;\n        }\n        machine orderStatus: OrderStatusKind from \"machines/order.machine.ts\";\n    }\n}\n";

const SHOP_DEPLOY: &str = "import \"shop.ddd\"\n\napplication ShopApp {\n    component orders: api {\n        design \"shop.ddd\"\n    }\n}\n";

fn write_shop() -> (PathBuf, PathBuf) {
    std::fs::create_dir_all(scratch_dir().join("machines")).expect("machines dir");
    write_source("shop.mox", SHOP_MOX);
    write_source("machines/order.machine.ts", SHOP_MACHINE);
    let design = write_source("shop.ddd", SHOP_DDD);
    let deploy = write_source("shop.deploy", SHOP_DEPLOY);
    (design, deploy)
}

#[test]
fn check_deploy_importing_a_design_with_a_machine_file_succeeds() {
    let (design, deploy) = write_shop();
    for file in [&design, &deploy] {
        let output = pherolang()
            .args(["check", file.to_str().unwrap()])
            .output()
            .expect("run pherolang check");
        assert!(
            output.status.success(),
            "{}: stderr: {:?}",
            file.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let output = pherolang()
        .args(["ir", deploy.to_str().unwrap()])
        .output()
        .expect("run pherolang ir");
    assert!(
        output.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let artifact: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("deploy artifact JSON");
    assert!(
        artifact.to_string().contains("\"orders\""),
        "the deploy artifact carries the component: {artifact}"
    );
}

/// The same design imported by a `.uc` gets its machine file too — every
/// importer of a `.ddd` shares the companion helper.
#[test]
fn check_usecase_importing_a_design_with_a_machine_file_succeeds() {
    write_shop();
    let usecase = write_source(
        "shop.uc",
        "import \"shop.mox\"\nimport \"shop.ddd\" as shop\n\nusecase TrackOrder {\n    subject Order: Order\n}\n",
    );
    let output = pherolang()
        .args(["check", usecase.to_str().unwrap()])
        .output()
        .expect("run pherolang check");
    assert!(
        output.status.success(),
        "the imported design compiles with its machine file: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}
