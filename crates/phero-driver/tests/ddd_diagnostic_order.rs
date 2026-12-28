//! Characterization test for the diagnostic emission ORDER of
//! `compile_ddd_file`: one design engineered to trip diagnostics in every
//! stage — the prologue (import buckets), rule 1, the per-module machine
//! scopes, the per-declaration lowering stages (services, designs with
//! rules 2/3/4/5/12/14/15 and the `children` child-operation blocks of
//! pherolang#179, searches with rule 11), and the deferred validations
//! (rules 11-binding, 6, 13, 9, 8, 10) — with the exact sequence of
//! severities and messages pinned. The strict value-semantics pass (DD2,
//! pherolang#299) is the last deferred stage and is pinned last.
//!
//! The stage decomposition of `compile_ddd_file` must keep this sequence
//! byte-identical: the goldens pin artifacts, this pins the interleaving.
//! The statement order inside `compile_ddd_file` (and now its stage
//! functions) is the spec — `docs/DDD.md`'s diagnostics chapter depends on
//! it.

use phero_driver::{compile_ddd_str, DddCompilation, Severity};
use phero_ir::{ActorModel, ActorsDef, CapabilityDef, TypeRef};

const DOMAIN: &str = r#"
package nz.example.order

enum Status {
    Draft as "D" = 0
    Open as "O" = 1
    Held as "H" = 2
}

class Cart {
    String label
    contains Item[] items opposite cart
}

class Item {
    container Cart cart opposite items
    String sku
    Status state
    contains Chapter[] chapters opposite item
}

class Chapter {
    container Item item opposite chapters
    String heading
}

class PhysicalMedia {
    String status
    refers Chapter media
}

class Money {
    int cents
}

class Report {
    String title
    op String render() {
        expr { title }
    }
}

class Badge {
    id readonly String badgeId
}
"#;

/// One design tripping every stage: the prologue (`missing.mox`), rule 1
/// (`base nz.example.nowhere`), module `alpha` (machine-scope ambiguity,
/// service-condition scope, rule 7 signatures, rules 2/3/4/5/12/14/15 on
/// the designs, rule 11 on the searches), module `beta` (duplicate
/// service/design, delegations, the rule-11 cross-module target), and a
/// duplicate `alpha` (rule 2 on module names). The deferred rules 6/13/9/8
/// fire after every module.
const DESIGN: &str = r#"
import "order.mox";
import "missing.mox";

application Order {
    base nz.example.nowhere

    module alpha {
        service Checkout {
            inject UnknownThing;
            inject ItemRepository;
            String grab(Mystery thing);
            protected save => ItemRepository.save;
            String twice();
            String twice();
            String zap() when (state == Open);
        }

        entity Ghost

        value Money
        value Money nonPersistent
        dto Money nonPersistent
        value Money scaffold !cache
        value Money repository MoneyRepository {
            findById;
        }
        entity Cart nonPersistent scaffold
        machine status: Status {
            initial Open;
            Open -> Held;
            terminal Held;
        }
        entity Item scaffold repository ItemRepository {
            findById;
            save;
        }
        machine state: Status {
            initial Open;
            Open -> Held;
            terminal Held;
        }
        entity Money

        value Badge

        children Item {
            boolean addWidget(String id) => widgets.add;
        }

        search AlphaSearch {
            entity Item
            text {
                ghost
                sku boost 0 analyzer ""
            }
            filters {
                cart
            }
            document {
                dup = sku;
                dup = sku;
                bad = sku +;
            }
            pagination {
                limit 100
                max 10
            }
        }
        search BetaSearch {
            entity Money
        }
        search GammaSearch {
            entity Report
        }
    }

    module beta {
        entity Report
        service Checkout {
            String go() capability UnknownCapability;
            finish => Checkout.nope;
            hop => GhostService.save;
        }
        entity Money
    }

    module alpha {
    }
}
"#;

fn compile() -> DddCompilation {
    compile_ddd_str(
        "design.ddd",
        DESIGN,
        &phero_driver::CompileInputs::from_domains(&[(
            "order.mox".to_string(),
            DOMAIN.to_string(),
        )]),
    )
}

fn compile_with_actors(actors: &ActorModel) -> DddCompilation {
    compile_ddd_str(
        "design.ddd",
        DESIGN,
        &phero_driver::CompileInputs::from_domains(&[(
            "order.mox".to_string(),
            DOMAIN.to_string(),
        )])
        .with_actors([("ops.actor".to_string(), actors.clone())]),
    )
}

fn actors_with(capabilities: &[&str]) -> ActorModel {
    let mut block = ActorsDef::new("Ops");
    for name in capabilities {
        block = block.capability(CapabilityDef::new(
            *name,
            TypeRef::Class {
                package: "nz.example.order".to_string(),
                name: "Item".to_string(),
            },
        ));
    }
    ActorModel::new().block(block)
}

/// The pinned emission order as `(severity, message)` pairs, ignoring the
/// per-file path tags (every diagnostic here belongs to `design.ddd`).
fn sequence(compilation: &DddCompilation) -> Vec<(Severity, String)> {
    compilation
        .diagnostics
        .iter()
        .map(|(path, diagnostic)| {
            assert_eq!(path, "design.ddd", "unexpected source file");
            (diagnostic.severity, diagnostic.message.clone())
        })
        .collect()
}

#[test]
fn the_diagnostic_emission_order_is_stable() {
    let compilation = compile();
    let actual = sequence(&compilation);
    // Filled from the current behavior — this test characterizes the
    // emission order so the stage decomposition of `compile_ddd_file`
    // cannot perturb it. The stages in order: the prologue (import
    // buckets), rule 1, module `alpha`'s machine scopes / services (the
    // condition scope check emits only for a module with no machine, and
    // the condition path walker reports the scoped-guard findings) /
    // designs / searches, modules `beta` and the duplicate `alpha`, then
    // the deferred validations (rule 11 binding, rule 6, rule 13, rule 9,
    // rule 8).
    let expected: Vec<(Severity, String)> = vec![
                    (Severity::Error, "E0328 imported file \"missing.mox\" was not provided".to_string()),
                    (Severity::Error, "E0869 unknown base package 'nz.example.nowhere'".to_string()),
                    (Severity::Error, "E0860 ambiguous state name 'Open' in module 'alpha': it is declared by more than one machine, so conditions cannot bind it".to_string()),
                    (Severity::Error, "E0860 ambiguous state name 'Held' in module 'alpha': it is declared by more than one machine, so conditions cannot bind it".to_string()),
                    (Severity::Error, "E0303 unknown type 'Mystery'".to_string()),
                    (Severity::Error, "E0850 duplicate operation 'twice' in service 'Checkout'".to_string()),
                    // pherolang#180 relaxed the single-machine condition scope:
                    // module `alpha` carries two machines, so the old
                    // "does not have exactly one machine-bearing design"
                    // error is gone and `zap`'s guard is scoped instead —
                    // `state` resolves (a unique machine field), `Open` is
                    // the ambiguous-state E0354 at the reference site (the
                    // checker's duplicate unknown-name error is suppressed).
                    (Severity::Error, "E0354 ambiguous machine scope: 'Open' is declared by more than one machine in module 'alpha'".to_string()),
                    (Severity::Error, "E0303 unknown type 'Ghost'".to_string()),
                    (Severity::Error, "E0852 value design 'Money': feature 'cents' is not readonly; a value object is immutable".to_string()),
                    (Severity::Error, "E0850 duplicate design for class 'Money'".to_string()),
                    (Severity::Error, "E0852 value design 'Money': feature 'cents' is not readonly; a value object is immutable".to_string()),
                    (Severity::Error, "E0850 duplicate design for class 'Money'".to_string()),
                    (Severity::Error, "E0850 duplicate design for class 'Money'".to_string()),
                    (Severity::Error, "E0856 '!cache' is meaningless; 'cache' defaults to off".to_string()),
                    (Severity::Error, "E0855 flag 'scaffold' requires an entity design; 'Money' is designed as a value".to_string()),
                    (Severity::Error, "E0852 value design 'Money': feature 'cents' is not readonly; a value object is immutable".to_string()),
                    (Severity::Error, "E0850 duplicate design for class 'Money'".to_string()),
                    (Severity::Error, "E0852 value design 'Money': feature 'cents' is not readonly; a value object is immutable".to_string()),
                    (Severity::Error, "E0855 repository 'MoneyRepository' requires an entity design; 'Money' is designed as a value".to_string()),
                    (Severity::Error, "E0857 flag 'nonPersistent' requires a value or dto design; 'Cart' is designed as an entity".to_string()),
                    (Severity::Error, "E0854 scaffolded entity 'Cart' declares no repository".to_string()),
                    (Severity::Error, "E0861 machine 'status' binds feature 'status' of 'Cart', which does not exist".to_string()),
                    (Severity::Error, "E0850 duplicate design for class 'Money'".to_string()),
                    // Stage 5b: the `children` block's diagnostics ride the
                    // design stage, after every design of the module.
                    (Severity::Error, "E0355 unknown child feature 'widgets' on 'Item'".to_string()),
                    (Severity::Error, "E0874 unknown text field 'ghost' on 'Item'".to_string()),
                    (Severity::Error, "E0875 boost of text field 'sku' must be at least 1".to_string()),
                    (Severity::Error, "E0875 analyzer of text field 'sku' must not be empty".to_string()),
                    (Severity::Error, "E0874 filter 'cart' is a class reference; only value features may filter".to_string()),
                    (Severity::Error, "E0850 duplicate document field 'dup' in search 'AlphaSearch'".to_string()),
                    (Severity::Error, "E0876 invalid document expression in field 'bad': unexpected trailing input".to_string()),
                    (Severity::Error, "E0873 pagination limit 100 exceeds the max 10".to_string()),
                    (Severity::Error, "E0850 duplicate service 'Checkout'".to_string()),
                    (Severity::Error, "E0850 duplicate design for class 'Money'".to_string()),
                    (Severity::Error, "E0850 duplicate module 'alpha'".to_string()),
                    (Severity::Error, "E0855 search 'GammaSearch' targets 'Report', which has no entity design in module 'alpha'".to_string()),
                    (Severity::Error, "E0858 entity 'Item' is contained by 'Cart'; only aggregate roots may declare a repository".to_string()),
                    (Severity::Error, "E0859 cross reference 'PhysicalMedia.media' to 'Chapter' escapes its aggregate rooted at 'Cart'".to_string()),
                    (Severity::Error, "E0877 unknown dependency 'UnknownThing'".to_string()),
                    (Severity::Error, "E0878 service 'Checkout' has no operation 'nope'".to_string()),
                    (Severity::Error, "E0878 unknown delegation target 'GhostService'".to_string()),
                    // The strict value-semantics pass (DD2, pherolang#299)
                    // runs after every other application-wide rule: `Badge`
                    // carries an `id` feature, so R-V1 fires here — after
                    // rule 10 (below) and the rest of stage 7.
                    (Severity::Error, "E0361 value design 'Badge' in module 'alpha' of application 'Order': feature 'badgeId' carries the 'id' modifier; a value object has no identity".to_string()),
    ];
    assert_eq!(
        actual,
        expected,
        "diagnostic sequence drifted:\nactual:\n{}",
        actual
            .iter()
            .map(|(severity, message)| format!("    ({severity:?}, {message:?}),"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn rule_10_emits_only_with_actors() {
    let plain = compile();
    let with_actors = compile_with_actors(&actors_with(&["KnownCapability"]));

    // Without an actor model the capability names are recorded unvalidated:
    // the plain sequence is the actors sequence minus the rule-10
    // diagnostics. They sit before the deferred value-semantics pass, which
    // therefore rides last in both runs.
    let mut expected = sequence(&with_actors);
    let capability_index = expected
        .iter()
        .position(|(_, message)| message.contains("unknown capability"))
        .expect("the with-actors run carries the rule-10 diagnostic");
    let capability = expected.remove(capability_index);
    assert!(
        capability.1.contains("UnknownCapability"),
        "the split-off diagnostic is the rule-10 one: {capability:?}"
    );
    assert_eq!(sequence(&plain), expected);
    assert!(
        expected
            .last()
            .is_some_and(|(_, message)| message.starts_with("E0361")),
        "the value-semantics pass emits after rule 10: {expected:?}"
    );
}
