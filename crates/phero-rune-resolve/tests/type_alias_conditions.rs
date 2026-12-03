//! RN20 (pherolang#439): a `typeAlias` keeps its conditions through
//! lowering, and resolution scopes the alias parameters inside them (the
//! Ecore `RosettaTypeWithConditions` scope), falling back to the file scope.

use phero_rune_model::{SemanticElement, SourceFile};
use phero_rune_resolve::{resolve, Resolution};

fn resolved(src: &str) -> Resolution {
    let source = SourceFile::new("test.rosetta", src.to_string());
    let (unit, syntax) = phero_rune_resolve::syntax::parse(&source);
    assert!(syntax.is_empty(), "{syntax:?}");
    let model = phero_rune_resolve::syntax::lower("test.rosetta", &unit.unwrap());
    resolve(vec![model])
}

const SOURCE: &str = r#"namespace test.alias.conditions

typeAlias Code(scheme string):
	string

	condition IsValid:
		scheme exists

	condition Unknown:
		nope exists
"#;

#[test]
fn alias_conditions_survive_lowering() {
    let resolution = resolved(SOURCE);
    let alias = resolution
        .files
        .iter()
        .flat_map(|file| &file.elements)
        .find_map(|element| match element {
            SemanticElement::TypeAlias(alias) if alias.name == "Code" => Some(alias),
            _ => None,
        })
        .expect("the alias lowers");
    let names: Vec<_> = alias
        .conditions
        .iter()
        .map(|condition| condition.name.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(names, ["IsValid", "Unknown"]);
}

#[test]
fn alias_parameters_are_in_scope_inside_conditions() {
    let resolution = resolved(SOURCE);
    let paths: Vec<_> = resolution
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.path.as_str()))
        .collect();
    // `scheme` binds to the parameter; only the unknown name reports.
    assert_eq!(
        paths,
        [(
            phero_diagnostics::E_RUNE_UNKNOWN_SYMBOL,
            "typeAlias Code.conditions[Unknown]"
        )]
    );
}
