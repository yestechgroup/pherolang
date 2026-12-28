//! Module-level `children <Class> { ... }` child operations (issue
//! pherolang#179): root-side operations over an aggregate's contained
//! children.
//!
//! A `children PayRun { ... }` block is validated against the root's design
//! in the same module and lowered onto it as `Design::child_operations`;
//! each operation carries the root's child feature and the child class the
//! feature resolves to (`ServiceOperation::child_scope`). The action
//! (`add`, `remove`, `save`) is a generate-time concern — the closed set is
//! validated here, but the wire shape keeps the signature and the child
//! scope only.
//!
//! The rules:
//!
//! - the target class resolves against the imported domains and has an
//!   entity design **in the same module** that is an aggregate root (a
//!   repository-bearing entity — rule 6's root, `E0358`);
//! - the child feature exists on the target class (extends-chain aware) and
//!   is a containment or cross reference (`E0355`);
//! - the action is `add`, `remove`, or `save` (`E0357`), with `add` and
//!   `remove` requiring a many-valued feature (`E0356`);
//! - child-operation names are unique per `children` target across every
//!   block (blocks merge in source order; the rule-2 duplicate convention);
//! - a `when` guard types against the operation's declared parameters, the
//!   child feature's target class as `self`, and the aggregate root under
//!   the `root` qualifier (issue pherolang#528): `root.<field>` resolves
//!   against the root class (an unknown field is `E0353`) and lowers a
//!   `ConditionScope::Root` row in `conditionPaths`, and the root's machine
//!   states bind as enum literals; a parameter named `root` on a guarded
//!   operation is `E0441`;
//! - a `capability` clause is checked and lowered exactly like a service
//!   operation's (rule 10, `E0419` when actor models are provided).
//!
//! Feature-level checks run only against a fully lowered union (a failed
//! domain may hide features and containments; its diagnostics already block
//! the artifact), and no child scope lowers then.

use phero_diagnostics::ddd::{
    E_CHILD_ACTION_NEEDS_COLLECTION, E_CHILD_ROOT_SHADOWED, E_UNKNOWN_CHILD_ACTION,
    E_UNKNOWN_CHILD_FEATURE, E_UNKNOWN_EXTEND_TARGET,
};
use phero_diagnostics::design::E_DUPLICATE_DESIGN_NAME;
use phero_ir::ddd::{ChildRef, Design, ServiceOperation, Stereotype};
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;
use crate::lower::{self, DomainPackage};

use super::machines::MachineScopes;
use super::*;

/// The closed child-operation action vocabulary: add an element to a
/// collection, remove one, or persist one (insert/replace).
pub(crate) const CHILD_ACTIONS: [&str; 3] = ["add", "remove", "save"];

/// Stage 5b — one module's `children` blocks, merged onto the designs of
/// their target classes. `design_index` maps every resolved design class
/// (package, class) to its position in `designs`, built by the design stage
/// in declaration order (the first design of a class wins, the rule-2
/// convention). Returns the stage's diagnostics.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_module_child_operations<'a>(
    module: &'a dsl::DddModule,
    design_source: &str,
    packages: &[DomainPackage],
    base: Option<&str>,
    union: Option<&phero_ir::Model>,
    machines: &MachineScopes,
    expr_context: Option<&phero_expr::TypeContext>,
    prep: &DesignPrep,
    design_index: &[((String, String), usize)],
    designs: &mut [Design],
    registries: &mut Registries<'a>,
) -> Vec<Diagnostic> {
    let mut local: Vec<Diagnostic> = Vec::new();
    // The merged child-operation names per `children` target: duplicate
    // detection spans every block, because blocks merge in source order.
    let mut declared: Vec<((String, String), Vec<String>)> = Vec::new();

    for extend in &module.extends {
        // The target must be a domain class (the rule-3 resolution).
        let help = format!(
            "a `children` target must be an aggregate root designed in module '{}'",
            module.name.text
        );
        // Resolution diagnostics are dropped: the unknown target is this
        // stage's own E0358, with the same help.
        let mut discarded: Vec<Diagnostic> = Vec::new();
        let target = lower::resolve_ddd_class(
            &class_type_ref(&extend.class),
            packages,
            base,
            &help,
            &mut discarded,
        );
        let Some(target) = target else {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_EXTEND_TARGET} unknown children target '{}': not a class \
                         declared in the imported domains",
                        extend.class.text
                    ),
                    Some(extend.class.span),
                )
                .with_help(help)
                .suggesting(discarded.pop().and_then(|error| error.rename)),
            );
            continue;
        };

        // The design must live in the same module (the search/projection
        // coupling rule: designs and their extensions stay local).
        let Some(&index) = design_index
            .iter()
            .find(|(key, _)| *key == target)
            .map(|(_, index)| index)
        else {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_EXTEND_TARGET} children target '{}' has no design in \
                         module '{}'",
                        extend.class.text, module.name.text
                    ),
                    Some(extend.class.span),
                )
                .with_help(help),
            );
            continue;
        };

        // An aggregate root: an entity design with a repository (rule 6's
        // root predicate — a contained entity may not declare one, so a
        // repository-bearing entity design that passed the deferred rule is
        // the root the children hang off).
        let design = &designs[index];
        if design.stereotype != Stereotype::Entity || design.repository.is_none() {
            let reason = if design.stereotype == Stereotype::Entity {
                "its entity design declares no repository".to_string()
            } else {
                let kind = match design.stereotype {
                    Stereotype::Value => "value",
                    Stereotype::Dto => "dto",
                    // The entity arm is unreachable (caught above).
                    Stereotype::Entity => "entity",
                };
                format!("its design is a {kind}, not an entity")
            };
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_EXTEND_TARGET} children target '{}' is not an aggregate \
                         root: {reason}",
                        extend.class.text
                    ),
                    Some(extend.class.span),
                )
                .with_help(
                    "child operations belong to the aggregate root; write the \
                     `children` block next to the repository-bearing entity \
                     design of the aggregate",
                ),
            );
            continue;
        }

        // The guard scope's machine states (issue pherolang#528): only the
        // root's own machine, so `Open` reads the root's state without the
        // module's other machines leaking in. No machine fields bind bare —
        // the root's field is `root.<field>`.
        let root_scopes = MachineScopes {
            machines: machines
                .machine_of_class(&target)
                .cloned()
                .into_iter()
                .collect(),
            fields: Vec::new(),
            ambiguous_states: Vec::new(),
        };

        // The target's merged child-operation names.
        let merged = match declared.iter().position(|(key, _)| *key == target) {
            Some(position) => position,
            None => {
                declared.push((target.clone(), Vec::new()));
                declared.len() - 1
            }
        };

        for op in &extend.operations {
            // Rule 2 — child-operation names are unique per `children` target.
            if declared[merged].1.contains(&op.name.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "duplicate child operation '{}' in children '{}'",
                            op.name.text, extend.class.text
                        ),
                        Some(op.name.span),
                    )
                    .numbered(E_DUPLICATE_DESIGN_NAME)
                    .with_help(format!(
                        "'{}' is already declared for this target",
                        op.name.text
                    )),
                );
            } else {
                declared[merged].1.push(op.name.text.clone());
            }

            // Rule 10 — the guarding capabilities (issue pherolang#528):
            // checked against the provided actor models like a service
            // operation's, independent of the domain union.
            for capability in &op.capabilities {
                registries.capability_checks.push(CapabilityCheck {
                    context: format!(
                        "child operation '{}' of children '{}'",
                        op.name.text, extend.class.text
                    ),
                    capability,
                });
            }
            // The guard names the aggregate root `root`; a parameter of that
            // name would shadow it, and the compiler never picks silently.
            // The shadowed guard then types without the root scope, so the
            // E0441 is its one root-cause diagnostic.
            let root_shadowed = op
                .params
                .iter()
                .any(|param| param.name.text == ROOT_QUALIFIER);
            if op.condition.is_some() {
                for param in op
                    .params
                    .iter()
                    .filter(|param| param.name.text == ROOT_QUALIFIER)
                {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_CHILD_ROOT_SHADOWED} parameter '{ROOT_QUALIFIER}' of child \
                                 operation '{}' in children '{}' shadows the root qualifier",
                                op.name.text, extend.class.text
                            ),
                            Some(param.name.span),
                        )
                        .with_help(format!(
                            "the guard reads the aggregate root as `{ROOT_QUALIFIER}.<field>`; \
                             rename the parameter"
                        )),
                    );
                }
            }

            // Rule 7 — the declared signature type-checks against the
            // domain model, exactly like a service operation's.
            let (return_type, return_multiplicity) = signature_type(
                &op.return_type,
                op.multiplicity.as_ref(),
                packages,
                base,
                &prep.dto_names,
                &mut local,
            );
            let params: Vec<phero_ir::ddd::DddParam> = op
                .params
                .iter()
                .map(|param| {
                    let (type_, multiplicity) = signature_type(
                        &param.type_ref,
                        param.multiplicity.as_ref(),
                        packages,
                        base,
                        &prep.dto_names,
                        &mut local,
                    );
                    record_dto_param(
                        registries,
                        format!(
                            "child operation '{}' of children '{}'",
                            op.name.text, extend.class.text
                        ),
                        &param.name.text,
                        &type_,
                        param.type_ref.span,
                    );
                    phero_ir::ddd::DddParam::new(param.name.text.clone(), type_)
                        .with_multiplicity(multiplicity)
                })
                .collect();

            // The child feature needs the fully lowered union; without it
            // the feature-level checks defer (the domain diagnostics
            // already block the artifact) and no child scope is invented.
            let Some(union) = union else {
                continue;
            };
            let features = class_features(union, &target.0, &target.1).unwrap_or_default();
            let Some(feature) = features
                .iter()
                .find(|feature| feature.name == op.feature.text)
            else {
                let eligible: Vec<String> = features
                    .iter()
                    .filter(|feature| is_child_feature(feature))
                    .map(|feature| feature.name.clone())
                    .collect();
                let help = if eligible.is_empty() {
                    format!(
                        "'{}' carries no containment or reference features",
                        target.1
                    )
                } else {
                    format!("'{}' declares: {}", target.1, eligible.join(", "))
                };
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_UNKNOWN_CHILD_FEATURE} unknown child feature '{}' on '{}'",
                            op.feature.text, extend.class.text
                        ),
                        Some(op.feature.span),
                    )
                    .with_help(help)
                    .with_suggestion(&op.feature.text, eligible),
                );
                continue;
            };
            if !is_child_feature(feature) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_UNKNOWN_CHILD_FEATURE} child feature '{}' of '{}' is an \
                             attribute; only containments and cross references have child \
                             aggregates",
                            op.feature.text, extend.class.text
                        ),
                        Some(op.feature.span),
                    )
                    .with_help("name a `contains` or `refers` feature of the aggregate root"),
                );
                continue;
            }
            let phero_ir::TypeRef::Class {
                package: child_package,
                name: child_name,
            } = &feature.type_
            else {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_UNKNOWN_CHILD_FEATURE} child feature '{}' of '{}' is not \
                             a class reference",
                            op.feature.text, extend.class.text
                        ),
                        Some(op.feature.span),
                    )
                    .with_help("a child feature must reference a class"),
                );
                continue;
            };
            let child_class = (child_package.clone(), child_name.clone());

            // The action vocabulary (the closed set) and the multiplicity
            // rule: add/remove act on elements, save persists one child.
            match op.action.text.as_str() {
                "add" | "remove" if !feature.multiplicity.is_many() => {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_CHILD_ACTION_NEEDS_COLLECTION} child operation '{}' in \
                                 children '{}': action '{}' requires a collection; feature '{}' \
                                 is single-valued",
                                op.name.text, extend.class.text, op.action.text, op.feature.text
                            ),
                            Some(op.action.span),
                        )
                        .with_help(format!(
                            "a single-valued child takes only `save`; declare '{}' as a \
                             many-valued containment to add and remove its elements",
                            op.feature.text
                        )),
                    );
                }
                "add" | "remove" | "save" => {}
                other => {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_CHILD_ACTION} unknown child action '{other}' in \
                                 child operation '{}' of children '{}'",
                                op.name.text, extend.class.text
                            ),
                            Some(op.action.span),
                        )
                        .with_help(format!("the actions are {}", CHILD_ACTIONS.join(", ")))
                        .with_suggestion(other, CHILD_ACTIONS),
                    );
                }
            }

            // The guard types against the declared parameters, the child
            // class as `self` (the child-op scope), and the aggregate root
            // as `root` (issue pherolang#528); it lowers verbatim, and every
            // `root.<field>` path lowers as a root-scoped condition path so
            // a consumer knows which record to load.
            let condition = op
                .condition
                .map(|span| crate::conditions::when_interior(design_source, span).to_string());
            let mut condition_paths = Vec::new();
            if let Some(span) = op.condition {
                condition_paths = check_condition(
                    design_source,
                    span,
                    ConditionCheck {
                        label: format!(
                            "child operation '{}' in children '{}'",
                            op.name.text, extend.class.text
                        ),
                        module: &module.name.text,
                        self_class: Some(&child_class),
                        scopes: &root_scopes,
                        injections: &[],
                        dependencies: &[],
                        union: Some(union),
                        context: expr_context,
                        params: &params,
                        root: (!root_shadowed).then_some(&target),
                    },
                    &mut local,
                );
            }

            let mut operation = ServiceOperation::new(op.name.text.clone())
                .with_return_multiplicity(return_multiplicity)
                .with_protected(op.is_protected)
                .with_child_scope(Some(ChildRef::new(
                    op.feature.text.clone(),
                    format!("{}.{}", child_class.0, child_class.1),
                    op.action.text.clone(),
                )));
            operation.return_type = Some(return_type);
            operation.params = params;
            operation.condition = condition;
            operation.condition_paths = condition_paths;
            operation.capabilities = op
                .capabilities
                .iter()
                .map(|capability| capability.text.clone())
                .collect();
            designs[index].child_operations.push(operation);
        }
    }
    local
}

/// Whether a feature is an eligible `children` child: a containment (aggregate
/// ownership) or a cross reference (the aggregate's named access to another
/// root's instance).
fn is_child_feature(feature: &phero_ir::Feature) -> bool {
    matches!(
        feature.kind,
        phero_ir::FeatureKind::Containment | phero_ir::FeatureKind::CrossReference
    )
}
