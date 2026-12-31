//! Zero outputs: the decimal engine keeps an exponent and a sign on zero
//! (`0E+1`, `-0`), and none of that may reach a JSON number
//! (crewbase#403: a PAYE of zero printed as `00` and refused the pay run).

use phero_backend_dmn::DecisionEngine;

const MODEL: &str = r#"
decision_model Zeros {
    inputs { income: double; pays: double; }

    decisions {
        decision tax {
            outputs { amount: AMOUNT; }
            logic table "./tax.md"
        }
    }

    requirements {
        information {
            tax requires income;
            tax requires pays;
        }
    }

    services {
        service tax_service {
            inputs { income pays }
            outputs { tax }
            encapsulates { tax }
        }
    }
}
"#;

/// The `amount` a one-rule table answers when its output cell is `formula`.
/// `pays` is always `52.0`, the float spelling hosts send: dividing a zero by
/// it is what raises the zero's exponent.
fn amount(formula: &str, income: serde_json::Value) -> serde_json::Value {
    answer("double", formula, income)
}

/// [`amount`], for a formula that answers text.
fn text(formula: &str, income: serde_json::Value) -> serde_json::Value {
    answer("string", formula, income)
}

fn answer(output_type: &str, formula: &str, income: serde_json::Value) -> serde_json::Value {
    let tables = vec![(
        "./tax.md".to_string(),
        format!(
            "\
| U | income | pays | amount |
|:-:|:------:|:----:|:------:|
|   |  `i`   | `i`  |  `o`   |
| 1 |   -    |  -   | {formula} |
"
        ),
    )];
    let compilation = phero_driver::compile_dmn_str(
        "zeros.dmn",
        &MODEL.replace("AMOUNT", output_type),
        &phero_driver::CompileInputs::default().with_tables(tables.clone()),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "zeros.dmn must compile clean: {:?}",
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| &diagnostic.message)
            .collect::<Vec<_>>()
    );
    let model = compilation.model.expect("zeros.dmn lowers");
    let evaluation = DecisionEngine::new(&model, &tables)
        .expect("the engine builds")
        .evaluate(
            "tax_service",
            &serde_json::json!({ "income": income, "pays": 52.0 }),
            || "2026-12-31T00:00:00Z".to_string(),
        )
        .unwrap_or_else(|error| panic!("`{formula}` over {income}: {error}"));
    match &evaluation.value {
        serde_json::Value::Object(outputs) => outputs["amount"].clone(),
        value => value.clone(),
    }
}

/// The New Zealand PAYE formula of the lowest `M` bracket.
const PAYE: &str =
    "floor(floor((income * 0.105 + income * 0.0175) / 52 * 100) / 100 * 52 / pays * 100) / 100";

#[test]
fn a_formula_that_comes_to_zero_answers_zero() {
    for income in [
        serde_json::json!(0),
        serde_json::json!(0.0),
        serde_json::json!(1),
    ] {
        assert_eq!(amount(PAYE, income.clone()), 0, "income {income}");
    }
    // The first answer above zero is untouched.
    assert_eq!(
        amount(PAYE, serde_json::json!(100)),
        serde_json::json!(0.23)
    );
}

#[test]
fn every_exponent_and_sign_of_zero_answers_the_same_zero() {
    for formula in [
        "income",
        "income / 0.1",
        "income / 0.001",
        "income * 0.001",
        "income * -1",
        "income * -1 / 0.001",
    ] {
        assert_eq!(amount(formula, serde_json::json!(0)), 0, "`{formula}`");
    }
}

#[test]
fn trailing_zeros_of_other_numbers_survive() {
    assert_eq!(amount("income / 0.001", serde_json::json!(3)), 3000);
    assert_eq!(amount("income * -100", serde_json::json!(5)), -500);
}

/// Text built inside a FEEL expression never passes through the JSON number
/// conversion, so this one holds the dsntk pin (dsntk-rs#21).
#[test]
fn a_zero_turned_into_text_prints_as_zero() {
    assert_eq!(text("string(income / pays)", serde_json::json!(0)), "0");
    assert_eq!(text("string([income / pays])", serde_json::json!(0)), "[0]");
}
