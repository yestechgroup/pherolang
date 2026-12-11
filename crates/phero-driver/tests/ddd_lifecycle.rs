//! pherolang#371: the persistence lifecycle of an entity design
//! (`lifecycle { … }`, E0428–E0432) and the capability scopes that
//! authorize its actions (`capability X on T { scope <Scope> }`,
//! E0750–E0752).

use phero_driver::{compile_actors_str, compile_ddd_str, CompileInputs, DddCompilation};
use phero_ir::ddd::{
    DeletedVisibility, DeletionMarker, DeletionPropagation, DeletionStrategy, Lifecycle, MarkerKind,
};
use phero_ir::CapabilityScope;

const DOMAIN: &str = r#"
package demo.shop

enum OrderStatus {
    Active = 0
    Archived = 1
}

class Order {
    id readonly String orderNo
    date[0..1] deletedAt
    boolean removed
    OrderStatus status
    String[] tags
    contains Line[] lines
}

class Line {
    String sku
}

class Customer {
    id readonly String customerNo
}
"#;

fn inputs() -> CompileInputs {
    CompileInputs::from_domains(&[("domain.mox".to_string(), DOMAIN.to_string())])
}

/// A design whose `Order` entity closes with `lifecycle`.
fn design(lifecycle: &str) -> String {
    format!(
        r#"import "domain.mox"

application Shop {{
    base demo.shop
    module orders {{
        service OrderService {{
            boolean seeDeleted() capability SeeDeletedOrders;
            boolean restore() capability RestoreOrder;
            boolean purge() capability PurgeOrder;
            boolean read() capability ReadCustomer;
        }}
        entity Order
            repository OrderRepository {{
                findById;
                delete;
            }}
            {lifecycle}
        entity Customer
            repository CustomerRepository {{
                findById;
            }}
    }}
}}
"#
    )
}

fn compile(lifecycle: &str) -> DddCompilation {
    compile_ddd_str("app.ddd", &design(lifecycle), &inputs())
}

fn messages(compilation: &DddCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

fn lifecycle_of(compilation: &DddCompilation, class: &str) -> Option<Lifecycle> {
    compilation
        .model
        .as_ref()
        .unwrap_or_else(|| panic!("the design compiles: {:?}", messages(compilation)))
        .modules
        .iter()
        .flat_map(|module| module.designs.iter())
        .find(|design| design.class.as_deref() == Some(class))
        .expect("the design is declared")
        .lifecycle
        .clone()
}

fn assert_error(compilation: &DddCompilation, needles: &[&str]) {
    assert!(
        compilation.model.is_none(),
        "the design must not lower: {:?}",
        messages(compilation)
    );
    let found = messages(compilation)
        .iter()
        .any(|message| needles.iter().all(|needle| message.contains(needle)));
    assert!(
        found,
        "no diagnostic contains {needles:?}: {:#?}",
        messages(compilation)
    );
}

// --- the lifecycle block -----------------------------------------------------

#[test]
fn a_design_without_a_lifecycle_carries_none() {
    let compilation = compile("");
    assert_eq!(lifecycle_of(&compilation, "Order"), None);
}

#[test]
fn a_soft_lifecycle_lowers_its_effective_defaults() {
    let compilation = compile("lifecycle {\n deletion Soft;\n marker Timestamp(deletedAt);\n }");
    let lifecycle = lifecycle_of(&compilation, "Order").expect("lowered");
    assert_eq!(lifecycle.deletion, DeletionStrategy::Soft);
    assert_eq!(
        lifecycle.visibility,
        Some(DeletedVisibility::ExcludeByDefault)
    );
    assert_eq!(lifecycle.propagation, DeletionPropagation::Restrict);
    let DeletionMarker {
        kind,
        field,
        value,
        field_type,
    } = lifecycle.marker.expect("soft deletion carries its marker");
    assert_eq!(kind, MarkerKind::Timestamp);
    assert_eq!(field, "deletedAt");
    assert_eq!(value, None);
    assert!(field_type.is_some(), "the marker carries its resolved type");
}

#[test]
fn every_member_lowers_as_written() {
    let compilation = compile(
        "lifecycle {\n deletion Soft;\n marker Status(status, Archived);\n \
         visibility ExplicitOnly;\n propagation SoftCascade;\n }",
    );
    let lifecycle = lifecycle_of(&compilation, "Order").expect("lowered");
    assert_eq!(lifecycle.deletion, DeletionStrategy::Soft);
    assert_eq!(lifecycle.visibility, Some(DeletedVisibility::ExplicitOnly));
    assert_eq!(lifecycle.propagation, DeletionPropagation::SoftCascade);
    let marker = lifecycle.marker.expect("marker");
    assert_eq!(marker.kind, MarkerKind::Status);
    assert_eq!(marker.value.as_deref(), Some("Archived"));
}

#[test]
fn a_boolean_marker_lowers() {
    let compilation = compile("lifecycle {\n deletion Soft;\n marker Boolean(removed);\n }");
    let marker = lifecycle_of(&compilation, "Order")
        .and_then(|lifecycle| lifecycle.marker)
        .expect("marker");
    assert_eq!(marker.kind, MarkerKind::Boolean);
}

#[test]
fn a_hard_lifecycle_carries_no_marker_or_visibility() {
    let compilation = compile("lifecycle {\n deletion Hard;\n propagation Cascade;\n }");
    assert_eq!(
        lifecycle_of(&compilation, "Order"),
        Some(Lifecycle {
            deletion: DeletionStrategy::Hard,
            marker: None,
            visibility: None,
            propagation: DeletionPropagation::Cascade,
        })
    );
}

#[test]
fn an_unknown_word_is_e0429_with_a_suggestion() {
    let compilation = compile("lifecycle {\n deletion Sfot;\n marker Timestamp(deletedAt);\n }");
    assert_error(&compilation, &["E0429", "Sfot"]);
    let help = compilation
        .diagnostics
        .iter()
        .find_map(|(_, diagnostic)| diagnostic.help.clone())
        .unwrap_or_default();
    assert!(help.contains("Soft"), "the help suggests Soft: {help}");
}

#[test]
fn a_missing_deletion_strategy_is_e0430() {
    let compilation = compile("lifecycle {\n propagation Cascade;\n }");
    assert_error(&compilation, &["E0430", "no deletion strategy"]);
}

#[test]
fn a_repeated_member_is_e0430() {
    let compilation = compile("lifecycle {\n deletion Hard;\n deletion Hard;\n }");
    assert_error(&compilation, &["E0430", "duplicate 'deletion'"]);
}

#[test]
fn soft_deletion_without_a_marker_is_e0432() {
    let compilation = compile("lifecycle {\n deletion Soft;\n }");
    assert_error(&compilation, &["E0432"]);
}

#[test]
fn hard_deletion_with_a_marker_or_visibility_is_e0432() {
    assert_error(
        &compile("lifecycle {\n deletion Hard;\n marker Boolean(removed);\n }"),
        &["E0432", "hard-deletes"],
    );
    assert_error(
        &compile("lifecycle {\n deletion Hard;\n visibility IncludeByDefault;\n }"),
        &["E0432", "hard-deletes"],
    );
    assert_error(
        &compile("lifecycle {\n deletion Hard;\n propagation SoftCascade;\n }"),
        &["E0432", "hard-deletes"],
    );
}

#[test]
fn a_marker_on_an_unknown_feature_is_e0431() {
    let compilation = compile("lifecycle {\n deletion Soft;\n marker Timestamp(gone);\n }");
    assert_error(&compilation, &["E0431", "'gone'"]);
}

#[test]
fn a_marker_whose_type_does_not_fit_its_kind_is_e0431() {
    assert_error(
        &compile("lifecycle {\n deletion Soft;\n marker Boolean(deletedAt);\n }"),
        &["E0431", "deletedAt"],
    );
    assert_error(
        &compile("lifecycle {\n deletion Soft;\n marker Timestamp(removed);\n }"),
        &["E0431", "removed"],
    );
    assert_error(
        &compile("lifecycle {\n deletion Soft;\n marker Boolean(tags);\n }"),
        &["E0431", "tags"],
    );
}

#[test]
fn a_status_marker_needs_a_literal_of_its_enum() {
    assert_error(
        &compile("lifecycle {\n deletion Soft;\n marker Status(status);\n }"),
        &["E0431", "names no status literal"],
    );
    assert_error(
        &compile("lifecycle {\n deletion Soft;\n marker Status(status, Gone);\n }"),
        &["E0431", "Gone"],
    );
    assert_error(
        &compile("lifecycle {\n deletion Soft;\n marker Timestamp(deletedAt, Gone);\n }"),
        &["E0431", "takes no literal"],
    );
}

#[test]
fn a_lifecycle_on_a_value_design_is_e0428() {
    let source = r#"import "domain.mox"

application Shop {
    base demo.shop
    module orders {
        value Line nonPersistent
            lifecycle {
                deletion Hard;
            }
    }
}
"#;
    let compilation = compile_ddd_str("app.ddd", source, &inputs());
    assert_error(&compilation, &["E0428"]);
}

#[test]
fn the_lifecycle_serializes_camel_case_and_round_trips() {
    let compilation = compile(
        "lifecycle {\n deletion Soft;\n marker Timestamp(deletedAt);\n \
         visibility IncludeByDefault;\n propagation SoftCascade;\n }",
    );
    let model = compilation.model.expect("compiles");
    let json = serde_json::to_string(&model).expect("serializes");
    assert!(json.contains(r#""deletion":"soft""#), "{json}");
    assert!(
        json.contains(r#""visibility":"includeByDefault""#),
        "{json}"
    );
    assert!(json.contains(r#""propagation":"softCascade""#), "{json}");
    let back: phero_ir::ddd::DddModel = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, model);
}

// --- capability scopes -------------------------------------------------------

const ACTORS: &str = r#"import "domain.mox"

actors Shop {
    actor Clerk
    capability SeeDeletedOrders on Order { scope CollectionVisibility }
    capability RestoreOrder on Order { scope Restore }
    capability PurgeOrder on Order { scope Purge }
    capability ReadCustomer on Customer

    grant Clerk {
        permit SeeDeletedOrders
        permit RestoreOrder
        permit PurgeOrder
        permit ReadCustomer
    }
}
"#;

fn compile_actors(source: &str, lifecycle: Option<&str>) -> phero_driver::ActorCompilation {
    let mut inputs = inputs();
    if let Some(lifecycle) = lifecycle {
        let design = compile(lifecycle)
            .model
            .expect("the design compiles standalone");
        inputs = inputs.with_designs([("app.ddd".to_string(), design)]);
    }
    compile_actors_str("shop.actor", source, &inputs)
}

fn actor_messages(compilation: &phero_driver::ActorCompilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .map(|(_, diagnostic)| diagnostic.message.clone())
        .collect()
}

#[test]
fn capability_scopes_lower_onto_the_artifact() {
    let compilation = compile_actors(ACTORS, None);
    let model = compilation
        .model
        .as_ref()
        .unwrap_or_else(|| panic!("compiles: {:?}", actor_messages(&compilation)));
    let scopes: Vec<(String, Option<CapabilityScope>)> = model.blocks[0]
        .capabilities
        .iter()
        .map(|capability| (capability.name.clone(), capability.scope))
        .collect();
    assert_eq!(
        scopes,
        vec![
            (
                "SeeDeletedOrders".to_string(),
                Some(CapabilityScope::CollectionVisibility)
            ),
            ("RestoreOrder".to_string(), Some(CapabilityScope::Restore)),
            ("PurgeOrder".to_string(), Some(CapabilityScope::Purge)),
            ("ReadCustomer".to_string(), None),
        ]
    );
    let json = serde_json::to_string(&model).expect("serializes");
    assert!(json.contains(r#""scope":"collectionVisibility""#), "{json}");
}

#[test]
fn an_unscoped_capability_serializes_without_a_scope_key() {
    let compilation = compile_actors(ACTORS, None);
    let model = compilation.model.expect("compiles");
    let json = serde_json::to_value(&model.blocks[0].capabilities[3]).expect("serializes");
    assert!(json.get("scope").is_none(), "{json}");
}

#[test]
fn an_unknown_scope_is_e0750_with_a_suggestion() {
    let source = ACTORS.replace("scope Purge", "scope Prge");
    let compilation = compile_actors(&source, None);
    let (_, diagnostic) = compilation
        .diagnostics
        .iter()
        .find(|(_, diagnostic)| diagnostic.message.contains("E0750"))
        .unwrap_or_else(|| panic!("E0750: {:?}", actor_messages(&compilation)));
    assert!(diagnostic.message.contains("'Prge'"));
    assert!(diagnostic
        .help
        .as_deref()
        .is_some_and(|help| help.contains("`Purge`")));
}

#[test]
fn scoped_capabilities_on_a_soft_deleting_class_pass() {
    let compilation = compile_actors(
        ACTORS,
        Some("lifecycle {\n deletion Soft;\n marker Timestamp(deletedAt);\n }"),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        actor_messages(&compilation)
    );
}

#[test]
fn a_scope_on_a_class_that_does_not_soft_delete_is_e0751() {
    for lifecycle in ["", "lifecycle {\n deletion Hard;\n }"] {
        let compilation = compile_actors(ACTORS, Some(lifecycle));
        let hits: Vec<String> = actor_messages(&compilation)
            .into_iter()
            .filter(|message| message.contains("E0751"))
            .collect();
        assert_eq!(hits.len(), 3, "every scoped capability: {hits:?}");
        assert!(hits
            .iter()
            .any(|message| message.contains("'SeeDeletedOrders' is scoped CollectionVisibility")));
    }
}

#[test]
fn without_designs_the_lifecycle_join_is_silent() {
    let compilation = compile_actors(ACTORS, None);
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        actor_messages(&compilation)
    );
}

#[test]
fn a_when_guard_on_a_collection_scoped_grant_is_e0752() {
    let source = ACTORS.replace(
        "permit SeeDeletedOrders\n",
        "permit SeeDeletedOrders when (removed)\n",
    );
    let compilation = compile_actors(&source, None);
    assert!(
        actor_messages(&compilation)
            .iter()
            .any(|message| message.contains("E0752") && message.contains("SeeDeletedOrders")),
        "{:?}",
        actor_messages(&compilation)
    );
    // A guard on a per-record scope is fine.
    let source = ACTORS.replace(
        "permit RestoreOrder\n",
        "permit RestoreOrder when (removed)\n",
    );
    let compilation = compile_actors(&source, None);
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        actor_messages(&compilation)
    );
}
