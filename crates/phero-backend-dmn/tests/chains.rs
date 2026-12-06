//! Decision chains through tables: a `logic table` decision reads an
//! information-required decision's result as an input column —
//! `<decision>.<output>` for a multi-output decision, `<decision>` for a
//! single-output one — and the engine evaluates the chain in one service
//! invocation, the value flowing along the requirement edge.

use phero_backend_dmn::DecisionEngine;
use phero_ir::dmn::DmnModel;

const MODEL: &str = r#"
decision_model Chain {
    inputs { hours: int; rate: int; bonus: int; }

    decisions {
        decision awe {
            outputs { amount: int; method: string; }
            logic table "./awe.md"
        }
        decision owp {
            output int;
            logic table "./owp.md"
        }
        decision greater_of {
            output int;
            logic table "./greater.md"
        }
    }

    requirements {
        information {
            awe requires hours;
            awe requires rate;
            owp requires bonus;
            greater_of requires awe;
            greater_of requires owp;
        }
    }

    services {
        service greater_of_service {
            inputs { hours rate bonus }
            outputs { greater_of }
            encapsulates { awe owp greater_of }
        }
    }
}
"#;

const AWE: &str = "\
| U | hours | rate | amount | method |
|:-:|:-----:|:----:|:------:|:------:|
|   |  `i`  | `i`  |  `o`   |  `o`   |
| 1 |   -   |  -   | hours * rate | \"weekly\" |
";

const OWP: &str = "\
| U | bonus | owp |
|:-:|:-----:|:---:|
|   |  `i`  | `o` |
| 1 |   -   | bonus * 10 |
";

const GREATER: &str = "\
| U | awe.amount | owp | greater |
|:-:|:----------:|:---:|:-------:|
|   |    `i`     | `i` |   `o`   |
| 1 |  >= owp    |  -  | awe.amount |
| 2 |  < owp     |  -  | owp |
";

fn tables() -> Vec<(String, String)> {
    vec![
        ("./awe.md".to_string(), AWE.to_string()),
        ("./owp.md".to_string(), OWP.to_string()),
        ("./greater.md".to_string(), GREATER.to_string()),
    ]
}

fn model() -> DmnModel {
    let compilation = phero_driver::compile_dmn_str(
        "chain.dmn",
        MODEL,
        &phero_driver::CompileInputs::default().with_tables(tables()),
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "chain.dmn must compile clean: {:?}",
        compilation
            .diagnostics
            .iter()
            .map(|(_, diagnostic)| &diagnostic.message)
            .collect::<Vec<_>>()
    );
    compilation.model.expect("chain.dmn lowers")
}

fn now() -> String {
    "2026-12-06T09:00:00Z".to_string()
}

#[test]
fn a_table_reads_required_decision_results_as_input_columns() {
    let engine = DecisionEngine::new(&model(), &tables()).expect("the engine builds");

    // awe.amount = 40 * 25 = 1000; owp = 50 * 10 = 500 → rule 1, awe wins.
    let evaluation = engine
        .evaluate(
            "greater_of_service",
            &serde_json::json!({ "hours": 40, "rate": 25, "bonus": 50 }),
            now,
        )
        .expect("the chain evaluates");
    assert_eq!(evaluation.value, serde_json::json!(1000));
    let greater = evaluation
        .provenance
        .rule_matches
        .iter()
        .find(|rule_match| rule_match.table_id == "greater_of")
        .expect("the downstream table evaluated");
    assert_eq!(greater.matched_rules, vec![0]);
    for upstream in ["awe", "owp"] {
        assert!(
            evaluation
                .provenance
                .rule_matches
                .iter()
                .any(|rule_match| rule_match.table_id == upstream),
            "provenance lists the upstream table '{upstream}': {:?}",
            evaluation.provenance.rule_matches
        );
    }

    // awe.amount = 10 * 25 = 250; owp = 500 → rule 2, owp wins.
    let evaluation = engine
        .evaluate(
            "greater_of_service",
            &serde_json::json!({ "hours": 10, "rate": 25, "bonus": 50 }),
            now,
        )
        .expect("the chain evaluates");
    assert_eq!(evaluation.value, serde_json::json!(500));
    let greater = evaluation
        .provenance
        .rule_matches
        .iter()
        .find(|rule_match| rule_match.table_id == "greater_of")
        .expect("the downstream table evaluated");
    assert_eq!(greater.matched_rules, vec![1]);
}
