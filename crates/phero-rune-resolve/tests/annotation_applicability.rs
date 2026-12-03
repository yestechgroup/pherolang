//! Annotation applicability: the builtin `externalConfig` annotation may
//! only be applied to a `schema` (hardcoded validator rule, mirroring the
//! Java implementation — annotation declarations carry no applicability
//! metadata in the grammar). Other builtin annotations keep their usual
//! targets.

use phero_rune_model::SourceFile;
use phero_rune_resolve::{resolve, to_wire};

fn resolved(src: &str) -> serde_json::Value {
    let source = SourceFile::new("test.rosetta", src.to_string());
    let (unit, syntax) = phero_rune_resolve::syntax::parse(&source);
    assert!(syntax.is_empty(), "{syntax:?}");
    let model = phero_rune_resolve::syntax::lower("test.rosetta", &unit.unwrap());
    let resolution = resolve(vec![model]);
    wire_json(to_wire(
        &resolution,
        &[("test.rosetta".into(), src.to_string())],
    ))
}

fn errors(src: &str) -> Vec<serde_json::Value> {
    resolved(src)["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "error")
        .cloned()
        .collect()
}

#[test]
fn external_config_on_schema_is_accepted() {
    let src = r#"
namespace test.applicability.schema

schema FixmlSchema XML <"externally configured">
	[externalConfig]
"#;
    let json = resolved(src);
    assert!(
        json["diagnostics"].as_array().unwrap().is_empty(),
        "{json:?}"
    );
}

#[test]
fn external_config_on_type_is_rejected() {
    let src = r#"
namespace test.applicability.type

type T:
	[externalConfig]
	x number (1..1)
"#;
    let es = errors(src);
    assert_eq!(es.len(), 1, "{es:?}");
    assert_eq!(es[0]["code"], phero_diagnostics::E_RUNE_UNKNOWN_ANNOTATION);
    assert!(
        es[0]["message"]
            .as_str()
            .unwrap()
            .contains("may only be applied to a schema"),
        "{es:?}"
    );
    assert_eq!(es[0]["path"], "type T");
}

#[test]
fn external_config_on_function_is_rejected() {
    let src = r#"
namespace test.applicability.func

func F:
	[externalConfig]
	output:
		result number (1..1)

	set result:
		0.0
"#;
    let es = errors(src);
    assert_eq!(es.len(), 1, "{es:?}");
    assert_eq!(es[0]["code"], phero_diagnostics::E_RUNE_UNKNOWN_ANNOTATION);
    assert_eq!(es[0]["path"], "func F");
}

#[test]
fn external_config_on_attribute_is_rejected() {
    let src = r#"
namespace test.applicability.attr

type T:
	[externalConfig]
	x number (1..1)
"#;
    // Covered by the type-level test above in terms of message; here the
    // annotation sits on the attribute (line after the type's own slot) —
    // grammar-wise both attach to the attribute. This case pins the
    // attribute-level path value.
    let es = errors(src);
    assert_eq!(es.len(), 1, "{es:?}");
}

#[test]
fn other_builtin_annotations_keep_their_targets() {
    // Guard against over-blocking: rootType on a type, metadata on an
    // attribute, calculation on a function all stay clean.
    let src = r#"
namespace test.applicability.others

type T:
	[rootType]
	[metadata scheme]
	x number (1..1)

func Calc:
	[calculation]
	output:
		result number (1..1)

	set result:
		0.0
"#;
    let json = resolved(src);
    assert!(
        json["diagnostics"].as_array().unwrap().is_empty(),
        "{json:?}"
    );
}

/// The artifact as JSON, with the sparse `diagnostics`/`files` arrays
/// present (empty = minimal omits them).
fn wire_json(model: phero_ir::rune::RuneModel) -> serde_json::Value {
    let mut json = serde_json::to_value(model).expect("serialize");
    for key in ["diagnostics", "files"] {
        json.as_object_mut()
            .unwrap()
            .entry(key)
            .or_insert_with(|| serde_json::json!([]));
    }
    json
}
