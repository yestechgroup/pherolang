//! In-memory conformance tests for [`phero_driver::project`] — the shared
//! host-side project resolver (Phase B of #117). Every test drives the
//! module through pure in-memory fetch closures: no disk, no files. The
//! fetch contract is the unit under test as much as the gathering itself —
//! `(importer, import) -> Option<(resolved key, text)>` for the `.ifml`
//! walk, `path -> Option<String>` for the path-keyed gatherers.

use std::collections::BTreeMap;

use phero_driver::project::{
    compile_actor_imports, compile_decision_imports, compile_domain_union, gather_deploy_imports,
    gather_domain_sources, gather_ifml_project, gather_usecase_imports, ActorImport,
    DecisionImport,
};

const WIDGET_MOX: &str = "package test.widgets\n\nclass Widget {\n    id readonly String widgetId\n    String label\n}\n";

const GADGET_MOX: &str = "package test.gadgets\n\nclass Gadget {\n    id readonly String gadgetId\n    String label\n}\n";

const OPS_ACTOR: &str = "import \"widgets.mox\"\n\nactors Ops {\n    actor Admin\n\n    capability Touch on Widget\n\n    grant Admin {\n        permit Touch\n    }\n}\n";

const BROKEN_ACTOR: &str = "import \"widgets.mox\"\n\nactors Ops {\n    actor Admin\n\n    capability Touch on Nope\n\n    grant Admin {\n        permit Touch\n    }\n}\n";

const DESIGN_DDD: &str = "import \"widgets.mox\";\n\napplication App {\n    base test.widgets\n    module core {\n        service WidgetService {\n            inject WidgetRepository;\n            Widget find(String widgetId);\n            findOne => WidgetRepository.findById;\n        }\n        entity Widget scaffold repository WidgetRepository {\n            findById;\n        }\n    }\n}\n";

const OPS_EVT: &str = "import \"widgets.mox\"\n\nevent WidgetMade version \"1.0.0\" {\n    widgetId: String;\n}\n\nchannel ops {\n    publishes WidgetMade;\n}\n";

const GUI_IFML: &str = "import \"pager.ifml\";\n\nmodule \"Pager\" {\n    input { page: Int }\n    output { total: Int }\n}\n";

const PAGER_IFML: &str = "view \"PagerPage\" {}\n";

const WIDGET_DMN: &str = "import \"widgets.mox\"\n\ndecision_model WidgetDecisions {\n    namespace test.decisions\n    inputs {\n        widget: Widget;\n    }\n    decisions {\n        decision WidgetVerdict {\n            outputs {\n                verdict: string;\n            }\n            logic table \"./tables/verdict.md\"\n        }\n    }\n    services {\n        service AssessWidget {\n            inputs { widget }\n            outputs { WidgetVerdict }\n        }\n    }\n}\n";

const VERDICT_TABLE: &str =
    "> # Widget verdict\n\n| U | verdict |\n|:-:|:-------:|\n|   |   `o`   |\n| 1 | \"ok\"   |\n";

/// The in-memory two-key fetch: `(importer, import) -> (resolved key,
/// text)`, exactly the contract [`phero_ifml::walk_ifml_imports`] and
/// [`gather_ifml_project`] impose on hosts.
fn pair_fetch(
    pairs: BTreeMap<(&'static str, &'static str), (&'static str, &'static str)>,
) -> impl FnMut(&str, &str) -> Option<(String, String)> {
    move |importer: &str, import: &str| {
        pairs
            .get(&(importer, import))
            .map(|(key, text)| ((*key).to_string(), (*text).to_string()))
    }
}

/// The in-memory path fetch: `resolved path -> text`, the contract the
/// path-keyed gatherers impose.
fn path_fetch(paths: BTreeMap<&'static str, &'static str>) -> impl FnMut(&str) -> Option<String> {
    move |key: &str| paths.get(key).cloned().map(str::to_string)
}

#[test]
fn gather_ifml_project_classifies_by_extension_and_dedups_by_resolved_key() {
    let entry = "import \"gui.ifml\";\nimport \"widgets.mox\";\nimport \"./widgets.mox\";\nimport \"ops.actor\";\nimport \"missing.mox\";\nimport \"missing.actor\";\nimport \"notes.txt\";\n";
    let mut host = pair_fetch(BTreeMap::from([
        (("app.ifml", "gui.ifml"), ("lib/gui.ifml", GUI_IFML)),
        (("gui.ifml", "pager.ifml"), ("lib/pager.ifml", PAGER_IFML)),
        (("app.ifml", "widgets.mox"), ("lib/widgets.mox", WIDGET_MOX)),
        (
            ("app.ifml", "./widgets.mox"),
            ("lib/widgets.mox", WIDGET_MOX),
        ),
        (("app.ifml", "ops.actor"), ("lib/ops.actor", OPS_ACTOR)),
        (
            ("lib/ops.actor", "widgets.mox"),
            ("lib/widgets.mox", WIDGET_MOX),
        ),
    ]));
    let project = gather_ifml_project("app.ifml", entry, &mut host);

    // Bundle keys are the as-written identities, nested walk included.
    assert_eq!(
        project.imports.get("app.ifml", "gui.ifml"),
        Some(GUI_IFML),
        "the .ifml import is provided under the walker's own key"
    );
    assert_eq!(
        project.imports.get("gui.ifml", "pager.ifml"),
        Some(PAGER_IFML),
        "nested .ifml imports provide under their as-written importer"
    );
    let identities: Vec<&str> = project.sources.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(identities, vec!["app.ifml", "gui.ifml", "pager.ifml"]);

    // Domains dedup by resolved key across two spellings of one import,
    // in walk order; the walker is not sent into them.
    assert_eq!(
        project.domains,
        vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())]
    );

    // The actor policy carries its own gathered `.mox` imports.
    assert_eq!(project.actors.len(), 1);
    assert_eq!(project.actors[0].key, "lib/ops.actor");
    assert_eq!(project.actors[0].source, OPS_ACTOR);
    assert_eq!(
        project.actors[0].domains,
        vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())]
    );

    // Missing `.mox`/`.actor` imports land in `unresolved` under the
    // importer's identity; unknown extensions are ignored entirely.
    assert_eq!(
        project.unresolved,
        vec![
            ("app.ifml".to_string(), "missing.mox".to_string()),
            ("app.ifml".to_string(), "missing.actor".to_string()),
        ]
    );
}

#[test]
fn gather_ifml_project_classifies_decision_imports_with_their_domains_and_tables() {
    let entry = "import \"verdicts.dmn\";\nimport \"missing.dmn\";\nimport \"notes.txt\";\n";
    let mut host = pair_fetch(BTreeMap::from([
        (
            ("app.ifml", "verdicts.dmn"),
            ("lib/verdicts.dmn", WIDGET_DMN),
        ),
        (
            ("lib/verdicts.dmn", "widgets.mox"),
            ("lib/widgets.mox", WIDGET_MOX),
        ),
        (
            ("lib/verdicts.dmn", "./tables/verdict.md"),
            ("lib/tables/verdict.md", VERDICT_TABLE),
        ),
    ]));
    let project = gather_ifml_project("app.ifml", entry, &mut host);

    // The decision model carries its own gathered `.mox` imports and
    // decision-table contents, keyed as written; the walker is not sent
    // into the `.dmn` (sources stay `.ifml`-only).
    let identities: Vec<&str> = project.sources.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(identities, vec!["app.ifml"]);
    assert_eq!(project.decisions.len(), 1);
    assert_eq!(project.decisions[0].key, "lib/verdicts.dmn");
    assert_eq!(project.decisions[0].source, WIDGET_DMN);
    assert_eq!(
        project.decisions[0].domains,
        vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())]
    );
    assert_eq!(
        project.decisions[0].tables,
        vec![("./tables/verdict.md".to_string(), VERDICT_TABLE.to_string())]
    );

    // A missing `.dmn` import is unresolved under the importer's
    // identity; unknown extensions stay ignored entirely.
    assert_eq!(
        project.unresolved,
        vec![("app.ifml".to_string(), "missing.dmn".to_string())]
    );
}

#[test]
fn compile_decision_imports_compiles_models_against_their_domains_and_tables() {
    let decisions = vec![DecisionImport {
        key: "lib/verdicts.dmn".to_string(),
        source: WIDGET_DMN.to_string(),
        domains: vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())],
        tables: vec![("./tables/verdict.md".to_string(), VERDICT_TABLE.to_string())],
        events: Vec::new(),
    }];
    let models = compile_decision_imports(&decisions).expect("model compiles against its inputs");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].services.len(), 1);
    assert_eq!(models[0].services[0].name, "AssessWidget");
}

#[test]
fn compile_decision_imports_reports_a_non_compiling_model() {
    let decisions = vec![DecisionImport {
        key: "lib/verdicts.dmn".to_string(),
        source: WIDGET_DMN.to_string(),
        // The model's types resolve against its own gathered domains: an
        // empty slice leaves `Widget` unknown — the hard error names the
        // import key.
        domains: Vec::new(),
        tables: vec![("./tables/verdict.md".to_string(), VERDICT_TABLE.to_string())],
        events: Vec::new(),
    }];
    let error = compile_decision_imports(&decisions).unwrap_err();
    assert!(
        error.contains("imported decision model lib/verdicts.dmn does not compile"),
        "unexpected error: {error}"
    );
}

#[test]
fn compile_actor_imports_compiles_policies_against_their_gathered_domains() {
    let actors = vec![ActorImport {
        key: "lib/ops.actor".to_string(),
        source: OPS_ACTOR.to_string(),
        domains: vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())],
    }];
    let models = compile_actor_imports(&actors).expect("policy compiles against its domains");
    assert_eq!(models.len(), 1);
}

#[test]
fn compile_actor_imports_reports_a_non_compiling_policy() {
    let actors = vec![ActorImport {
        key: "lib/ops.actor".to_string(),
        source: BROKEN_ACTOR.to_string(),
        domains: vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())],
    }];
    let error = compile_actor_imports(&actors).unwrap_err();
    assert!(
        error.contains("imported actor model lib/ops.actor does not compile"),
        "unexpected error: {error}"
    );
}

/// pherolang#458: the issue's cross-package pair — `dep` uses `base`'s
/// `Identifier` by bare name, legal in a multi-package `.mox` compile.
const BASE_MOX: &str = "package nz.example.base\ntype Identifier wraps String\n";

const DEP_MOX: &str = "package nz.example.dep\nenum Status {\n    Open = 0\n    Closed = 1\n}\nclass Ticket {\n    id readonly Identifier ticketId\n    Status status\n}\n";

fn pair(path: &str, source: &str) -> (String, String) {
    (path.to_string(), source.to_string())
}

#[test]
fn compile_domain_union_resolves_bare_cross_package_types() {
    let union = compile_domain_union(&[pair("base.mox", BASE_MOX), pair("dep.mox", DEP_MOX)])
        .expect("the cross-package union compiles (pherolang#458)");
    let names: Vec<&str> = union
        .packages
        .iter()
        .map(|package| package.name.as_str())
        .collect();
    assert_eq!(names, vec!["nz.example.base", "nz.example.dep"]);
    let json = serde_json::to_value(&union).expect("serializes");
    let ticket_id = json["packages"][1]["classes"]
        .as_array()
        .and_then(|classes| classes.iter().find(|class| class["name"] == "Ticket"))
        .and_then(|class| class["features"].as_array())
        .and_then(|features| {
            features
                .iter()
                .find(|feature| feature["name"] == "ticketId")
        })
        .expect("Ticket.ticketId is lowered")
        .to_string();
    assert!(
        ticket_id.contains("nz.example.base") && ticket_id.contains("Identifier"),
        "ticketId is typed as the base package's Identifier: {ticket_id}"
    );
}

#[test]
fn compile_domain_union_still_rejects_a_genuinely_unknown_type() {
    let dep = DEP_MOX.replace("Identifier ticketId", "Nope ticketId");
    let error = compile_domain_union(&[pair("base.mox", BASE_MOX), pair("dep.mox", &dep)])
        .expect_err("an unknown type still fails the union");
    assert!(
        error.starts_with("imported domain dep.mox does not compile") && error.contains("Nope"),
        "unexpected error: {error}"
    );
}

/// The parity contract (pherolang#458): over the same sources, the union
/// accepts exactly what the multi-file `.mox` compile accepts.
#[test]
fn compile_domain_union_accepts_what_compile_files_accepts() {
    let unknown = DEP_MOX.replace("Identifier ticketId", "Nope ticketId");
    let sets: Vec<Vec<(String, String)>> = vec![
        vec![pair("base.mox", BASE_MOX), pair("dep.mox", DEP_MOX)],
        vec![pair("dep.mox", DEP_MOX), pair("base.mox", BASE_MOX)],
        vec![pair("w.mox", WIDGET_MOX), pair("g.mox", GADGET_MOX)],
        vec![pair("base.mox", BASE_MOX), pair("dep.mox", &unknown)],
        vec![pair("dep.mox", DEP_MOX)],
    ];
    for set in sets {
        let files = phero_driver::compile_files(&set, &phero_driver::DomainImports::default());
        let accepted = files.model.is_some() && files.diagnostics.is_empty();
        let union = compile_domain_union(&set);
        assert_eq!(
            union.is_ok(),
            accepted,
            "parity broke for {:?}: union {union:?}",
            set.iter().map(|(path, _)| path).collect::<Vec<_>>()
        );
        if let Ok(union) = union {
            assert_eq!(Some(union), files.model);
        }
    }
}

#[test]
fn compile_domain_union_unions_packages_and_reports_diagnostics() {
    let union = compile_domain_union(&[
        ("lib/widgets.mox".to_string(), WIDGET_MOX.to_string()),
        ("lib/gadgets.mox".to_string(), GADGET_MOX.to_string()),
    ])
    .expect("both domains compile");
    let names: Vec<&str> = union
        .packages
        .iter()
        .map(|package| package.name.as_str())
        .collect();
    assert_eq!(names, vec!["test.widgets", "test.gadgets"]);

    // The empty union is valid — hosts decide what empty means.
    assert!(compile_domain_union(&[]).unwrap().packages.is_empty());

    let broken = "package test.bad\n\nclass {";
    let error =
        compile_domain_union(&[("lib/bad.mox".to_string(), broken.to_string())]).unwrap_err();
    assert!(
        error.starts_with("imported domain lib/bad.mox does not compile"),
        "unexpected error: {error}"
    );
}

#[test]
fn gather_domain_sources_dedups_by_resolved_key_and_skips_missing() {
    let source = "import \"widgets.mox\"\nimport \"./widgets.mox\"\nimport \"missing.mox\"\n";
    let imports = |_: &str| {
        vec![
            "widgets.mox".to_string(),
            "./widgets.mox".to_string(),
            "missing.mox".to_string(),
        ]
    };
    let mut host = path_fetch(BTreeMap::from([("lib/widgets.mox", WIDGET_MOX)]));
    let domains = gather_domain_sources("lib/app.mox", source, imports, &mut host);
    assert_eq!(
        domains,
        vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())],
        "two spellings of one import dedup by resolved key; the missing one skips silently"
    );
}

#[test]
fn gather_usecase_imports_buckets_all_four_kinds() {
    let mut host = path_fetch(BTreeMap::from([
        ("lib/widgets.mox", WIDGET_MOX),
        ("lib/app.ddd", DESIGN_DDD),
        ("lib/ops.actor", OPS_ACTOR),
        ("lib/ops.evt", OPS_EVT),
    ]));
    let imports = |_: &str| {
        vec![
            "widgets.mox".to_string(),
            "app.ddd".to_string(),
            "ops.actor".to_string(),
            "ops.evt".to_string(),
        ]
    };
    let buckets = gather_usecase_imports("lib/app.uc", "// uc", imports, &mut host)
        .expect("every import gathers and compiles");
    assert_eq!(
        buckets.domains,
        vec![("lib/widgets.mox".to_string(), WIDGET_MOX.to_string())]
    );
    assert_eq!(buckets.designs.len(), 1);
    assert_eq!(buckets.designs[0].0, "lib/app.ddd");
    assert_eq!(buckets.actors.len(), 1);
    assert_eq!(buckets.actors[0].0, "lib/ops.actor");
    assert_eq!(buckets.events.len(), 1);
    assert_eq!(buckets.events[0].0, "lib/ops.evt");
}

#[test]
fn gather_usecase_imports_errors_on_a_missing_import() {
    let imports = |_: &str| vec!["missing.mox".to_string()];
    let mut host = path_fetch(BTreeMap::new());
    let error = gather_usecase_imports("lib/app.uc", "// uc", imports, &mut host).unwrap_err();
    assert_eq!(
        error,
        "cannot read imported file lib/missing.mox (imported by lib/app.uc)"
    );
}

/// Depth-≥2 flow nesting: `a.ifml` imports `sub/b.ifml`, which imports
/// `c.ifml`, whose module `a.ifml` uses. The walker recurses under
/// as-written import strings, so the deploy gather must map identities to
/// resolved keys — a bridge that treats every importer as a disk path
/// resolves `c.ifml` against the process CWD and the flow fails to
/// compile.
#[test]
fn gather_deploy_imports_resolves_nested_flow_imports_relative_to_their_importer() {
    const NESTED_C_IFML: &str =
        "module \"Widget\" { input { count: Int } output { total: Int } }\n";
    const NESTED_B_IFML: &str = "import \"c.ifml\";\n";
    const NESTED_A_IFML: &str =
        "import \"sub/b.ifml\";\n\nview \"List\" { use \"Widget\" as widget { count: 1; } }\n";
    let mut host = path_fetch(BTreeMap::from([
        ("lib/a.ifml", NESTED_A_IFML),
        ("lib/sub/b.ifml", NESTED_B_IFML),
        ("lib/sub/c.ifml", NESTED_C_IFML),
    ]));
    let imports = |_: &str| vec!["a.ifml".to_string()];
    let pairs = gather_deploy_imports("lib/app.deploy", "// deploy", imports, &mut host)
        .expect("the nested flow closure gathers and compiles");
    assert_eq!(pairs.flows.len(), 1);
    assert_eq!(pairs.flows[0].0, "lib/a.ifml");
}

#[test]
fn gather_deploy_imports_compiles_design_and_flow_pairs() {
    let mut host = path_fetch(BTreeMap::from([
        ("lib/widgets.mox", WIDGET_MOX),
        ("lib/app.ddd", DESIGN_DDD),
        ("lib/gui.ifml", GUI_IFML),
        ("lib/pager.ifml", PAGER_IFML),
    ]));
    let imports = |_: &str| vec!["app.ddd".to_string(), "gui.ifml".to_string()];
    let pairs = gather_deploy_imports("lib/app.deploy", "// deploy", imports, &mut host)
        .expect("both pairs gather and compile");
    assert_eq!(pairs.designs.len(), 1);
    assert_eq!(pairs.designs[0].0, "lib/app.ddd");
    assert_eq!(pairs.flows.len(), 1);
    assert_eq!(pairs.flows[0].0, "lib/gui.ifml");
}

#[test]
fn gather_deploy_imports_errors_on_a_missing_flow() {
    let mut host = path_fetch(BTreeMap::from([
        ("lib/widgets.mox", WIDGET_MOX),
        ("lib/app.ddd", DESIGN_DDD),
    ]));
    let imports = |_: &str| vec!["app.ddd".to_string(), "gui.ifml".to_string()];
    let error =
        gather_deploy_imports("lib/app.deploy", "// deploy", imports, &mut host).unwrap_err();
    assert!(
        error.contains("cannot read imported file lib/gui.ifml"),
        "unexpected error: {error}"
    );
}

// --- imported designs carry their machine files (pherolang#460) ------------

const SHOP_MOX: &str = "package nz.example.shop\nenum OrderStatusKind {\n    Pending = 0\n    Shipped = 1\n}\nclass Order {\n    id readonly String orderId\n    OrderStatusKind orderStatus\n}\n";

const SHOP_MACHINE: &str = "import { createMachine } from 'xstate';\nexport const orderMachine = createMachine({\n  id: 'order',\n  initial: 'Pending',\n  states: {\n    Pending: { on: { Ship: 'Shipped' } },\n    Shipped: { type: 'final' },\n  },\n});\n";

const SHOP_DDD: &str = "import \"shop.mox\";\n\napplication Shop {\n    base nz.example.shop\n    module orders {\n        service OrderService {\n            inject OrderRepository;\n            ship => OrderRepository.save transition OrderStatusKind.Ship when (orderStatus == Pending);\n        }\n        entity Order scaffold repository OrderRepository {\n            findById;\n            save;\n        }\n        machine orderStatus: OrderStatusKind from \"machines/order.machine.ts\";\n    }\n}\n";

fn shop_files() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("lib/shop.mox", SHOP_MOX),
        ("lib/shop.ddd", SHOP_DDD),
        ("lib/machines/order.machine.ts", SHOP_MACHINE),
    ])
}

#[test]
fn gather_deploy_imports_provides_an_imported_designs_machine_files() {
    let files = shop_files();
    let mut asked: Vec<String> = Vec::new();
    let mut host = |key: &str| -> Option<String> {
        asked.push(key.to_string());
        files.get(key).map(|text| text.to_string())
    };
    let imports = |_: &str| vec!["shop.ddd".to_string()];
    let pairs = gather_deploy_imports("lib/app.deploy", "// deploy", imports, &mut host)
        .expect("the design compiles with its machine file (pherolang#460)");
    assert_eq!(pairs.designs.len(), 1);
    assert!(
        asked
            .iter()
            .any(|key| key == "lib/machines/order.machine.ts"),
        "the machine file is read relative to the declaring design: {asked:?}"
    );
    let design = serde_json::to_string(&pairs.designs[0].1).expect("serializes");
    assert!(
        design.contains("machines/order.machine.ts"),
        "the design's machine reference keeps the written path: {design}"
    );
}

/// The companion gatherer reads each declaring file's references once,
/// keyed by the written path and resolved relative to that file.
#[test]
fn gather_ddd_app_imports_records_the_machine_references_unread() {
    let files = shop_files();
    let mut host = path_fetch(files.clone());
    let gathered =
        phero_driver::project::gather_ddd_app_imports("lib/shop.ddd", SHOP_DDD, &mut host);
    assert_eq!(
        gathered.machine_refs,
        vec![phero_driver::project::MachineRef {
            design: "lib/shop.ddd".to_string(),
            written: "machines/order.machine.ts".to_string(),
            resolved: "lib/machines/order.machine.ts".to_string(),
        }]
    );
}

/// The shared-companion guard (pherolang#460): every host of a `.ddd` — the
/// root compile and each importing surface's gatherer — compiles the same
/// artifact, so the next companion kind cannot be missed by one host.
#[test]
fn every_design_host_receives_the_same_companions() {
    let files = shop_files();
    let mut host = path_fetch(files.clone());
    let gathered =
        phero_driver::project::gather_ddd_app_imports("lib/shop.ddd", SHOP_DDD, &mut host);
    let inputs = gathered.with_companions(
        phero_driver::CompileInputs::from_domains(&gathered.domains),
        &mut host,
    );
    let root = phero_driver::compile_ddd_app_str("lib/shop.ddd", SHOP_DDD, &[], &inputs);
    assert!(root.diagnostics.is_empty(), "{:?}", root.diagnostics);
    let root = serde_json::to_string(&root.model.expect("the root compiles")).expect("json");

    let imports = |_: &str| vec!["shop.ddd".to_string()];
    let deploy = gather_deploy_imports("lib/app.deploy", "// deploy", imports, &mut host)
        .expect("deploy gathers");
    let usecase = gather_usecase_imports("lib/app.uc", "// uc", imports, &mut host)
        .expect("use case gathers");
    let case = phero_driver::project::gather_case_imports(
        "lib/app.cmmn",
        "// cmmn",
        &|_: &str| vec!["shop.ddd".to_string()],
        &mut host,
    )
    .expect("case gathers");
    for (host_name, designs) in [
        ("deploy", &deploy.designs),
        ("usecase", &usecase.designs),
        ("cmmn", &case.designs),
    ] {
        assert_eq!(designs.len(), 1, "{host_name}");
        assert_eq!(
            serde_json::to_string(&designs[0].1).expect("json"),
            root,
            "{host_name} compiles the design with every companion"
        );
    }
}
