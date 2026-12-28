//! Semantic lowering and validation for `.cmmn` case-management sources:
//! the `.cmmn` counterpart of [`crate::usecases`] and [`crate::events`].
//!
//! This module is salsa-free; the driver's tracked queries call into it via
//! [`compile_cmmn_file`]. The normative contract — entry points, resolution
//! semantics, and the validation rules — is documented on
//! [`compile_cmmn_str`](crate::compile_cmmn_str).
//!
//! The engine mirrors [`crate::usecases::compile_usecase_file`]: parse
//! diagnostics and domain diagnostics propagate under their own file paths,
//! the `.cmmn` file's own diagnostics are tagged with its path, and any
//! error-severity diagnostic anywhere drops the artifact. Case-file item
//! types resolve through the shared domain namespace helper
//! ([`crate::lower::resolve_ddd_type`]) — never re-implemented here — while
//! role, plan-item, design, and event lookups run against the pre-compiled
//! artifacts the caller provides (the `.deploy` pattern), and `when`
//! conditions type-check against a synthetic case universe (the
//! [`crate::deploy`] policy pattern): the case file as a root class, plan
//! items as classes of boolean transition predicates.

use std::collections::BTreeSet;

use phero_ir::cmmn::{
    CaseDef, CaseFileItem, CaseFileTransition, CmmnModel, ControlRules, Criterion,
    DecisionTaskBinding, OnPart, OperationRef, ParameterSource, PlanItem, PlanItemKind,
    PlanItemTransition, PlanningMode, Role, ServiceDef, StageBody, TaskDef, TimerDef,
};
use phero_ir::ddd::DddModel;
use phero_ir::dmn::DmnModel;
use phero_ir::events::EventModel;
use phero_ir::{ActorModel, Multiplicity, TypeRef};
use phero_syntax::ast as dsl;
use phero_syntax::Span;

use phero_diagnostics::cmmn::E_EXECUTE_ABSTRACT_OPERATION;
use phero_diagnostics::cmmn::{
    E_AMBIGUOUS_CASE_EVENT, E_AMBIGUOUS_EXECUTE_SERVICE, E_CASE_EMITS_UNKNOWN_EVENT,
    E_CASE_FILE_NON_ROOT, E_DECISION_INPUT_UNSUPPLIED, E_DECISION_OUTPUT_UNMATCHED,
    E_DUPLICATE_CASE, E_DUPLICATE_CASE_NAME, E_DUPLICATE_ROLE, E_INVALID_CASE_START,
    E_INVALID_CASE_VERSION, E_INVALID_CRITERION_CONDITION, E_INVALID_TIMER,
    E_MILESTONE_EXIT_CRITERIA, E_MISPLACED_CLAUSE, E_MISPLACED_EMITS, E_MISPLACED_REQUIRES,
    E_MISSING_EXECUTE, E_MISSING_INVOKES, E_NON_BOOLEAN_CRITERION_CONDITION,
    E_PERFORMER_NOT_GRANTED, E_SERVICE_CAPABILITY_UNREACHABLE, E_TIMER_FORBIDDEN_MEMBER,
    E_UNBOUND_SERVICE_PARAMETER, E_UNKNOWN_CASE_CAPABILITY, E_UNKNOWN_CASE_EVENT,
    E_UNKNOWN_DECISION_BINDING, E_UNKNOWN_DECISION_SERVICE, E_UNKNOWN_DESIGN_ALIAS,
    E_UNKNOWN_EXECUTE_OPERATION, E_UNKNOWN_EXECUTE_SERVICE, E_UNKNOWN_ON_PART_SOURCE,
    E_UNKNOWN_PERFORMER_ROLE, E_UNKNOWN_ROLE_ACTOR, E_UNKNOWN_TRANSITION,
};
use phero_diagnostics::dmn::{
    E_AMBIGUOUS_SERVICE_VERSION, E_NO_USABLE_SERVICE_VERSION, E_PINNED_VERSION_NOT_AVAILABLE,
};

use crate::conditions::{
    check_condition, when_interior, ConditionSpanning, ConditionTriage, ConditionWording,
    LintWording, ParseErrorPolicy,
};
use crate::diagnostic::Diagnostic;
use crate::engine_common;
use crate::lower::{self, DomainUnit};
use crate::pipeline;

/// The plan-item standard events an [`OnPart::Item`] may watch, in
/// vocabulary order.
const PLAN_ITEM_TRANSITIONS: [(&str, PlanItemTransition); 7] = [
    ("create", PlanItemTransition::Create),
    ("enable", PlanItemTransition::Enable),
    ("start", PlanItemTransition::Start),
    ("complete", PlanItemTransition::Complete),
    ("terminate", PlanItemTransition::Terminate),
    ("fail", PlanItemTransition::Fail),
    ("occur", PlanItemTransition::Occur),
];

/// The case-file transitions an [`OnPart::CaseFile`] may watch, in
/// vocabulary order.
const CASE_FILE_TRANSITIONS: [(&str, CaseFileTransition); 5] = [
    ("create", CaseFileTransition::Create),
    ("update", CaseFileTransition::Update),
    ("delete", CaseFileTransition::Delete),
    ("addChild", CaseFileTransition::AddChild),
    ("removeChild", CaseFileTransition::RemoveChild),
];

/// The name universes of one case: plan items and case-file items share one
/// namespace (rule 5) so every criterion on-part resolves unambiguously;
/// roles are separate.
struct CaseNames {
    /// Case-file item names, in declaration order.
    file_items: Vec<String>,
    /// Plan item names (the whole containment tree, stages included), in
    /// depth-first declaration order.
    plan_items: Vec<String>,
}

impl CaseNames {
    /// `true` when the name is declared, as either kind.
    fn known(&self, name: &str) -> bool {
        self.file_items.iter().any(|item| item == name)
            || self.plan_items.iter().any(|item| item == name)
    }

    /// The kind the name was declared as — `true` for a case-file item.
    fn is_file_item(&self, name: &str) -> bool {
        self.file_items.iter().any(|item| item == name)
    }
}

/// Lowers and validates one parsed `.cmmn` file against its imported
/// domains and the pre-compiled design, actor, and event artifacts its
/// imports resolve to. Returns the case artifact (or `None` when any
/// error-severity diagnostic was produced anywhere) plus the diagnostics
/// from every file, each tagged with its path.
///
/// See [`compile_cmmn_str`](crate::compile_cmmn_str) for the normative
/// contract.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_cmmn_file(
    path: &str,
    source: &str,
    ast: Option<&dsl::CmmnFile>,
    parse_diagnostics: &[Diagnostic],
    domains: &[DomainUnit],
    designs: &[(String, DddModel)],
    actors: &[(String, ActorModel)],
    events: &[(String, EventModel)],
    decisions: &[(String, DmnModel)],
) -> (Option<CmmnModel>, Vec<(String, Diagnostic)>) {
    let imports = ast.map(|file| file.imports.as_slice()).unwrap_or_default();

    let hits =
        engine_common::five_bucket_hits(imports, path, domains, designs, actors, events, decisions);
    let import_diagnostics = engine_common::import_hit_diagnostics(
        imports,
        &hits,
        None,
        Some("alias the `.ddd` design an `execute` binding names"),
        |_| None,
    );

    let diags = pipeline::engine_diags(path, parse_diagnostics, import_diagnostics, domains);

    let Some(ast) = ast else {
        return (None, diags);
    };

    // The `.cmmn` file's own diagnostics collect here (tagged with `path`
    // at the end), per case in source order; within a case: uniqueness
    // first, then roles, case-file items, and plan items (kind checks,
    // execute resolution, criteria, conditions) — each in declaration
    // order.
    let mut local: Vec<Diagnostic> = Vec::new();
    let packages = lower::domain_namespaces(domains);

    // Design imports by alias (rule 7): the first aliased design match per
    // alias wins.
    let designs_by_alias = engine_common::designs_by_alias(imports, &hits, designs, path);

    let mut model = CmmnModel::new();
    let mut case_names: Vec<(String, Span)> = Vec::new();

    for decl in &ast.cases {
        // Rule 2 — case names are unique within the file (the shared
        // `register_unique_declared` shape, carrying the band's code).
        if case_names.iter().any(|(seen, _)| *seen == decl.name) {
            local.push(
                Diagnostic::error(
                    format!("{E_DUPLICATE_CASE} duplicate case '{}'", decl.name),
                    Some(decl.span),
                )
                .with_help(format!("'{}' is already declared in this file", decl.name)),
            );
        } else {
            case_names.push((decl.name.clone(), decl.span));
        }

        // Rule 3 — roles: unique names, `.actor` bindings resolve.
        let mut roles: Vec<Role> = Vec::new();
        for role in &decl.roles {
            if roles.iter().any(|seen| seen.name == role.name) {
                local.push(Diagnostic::error(
                    format!(
                        "{E_DUPLICATE_ROLE} duplicate role '{}' in case '{}'",
                        role.name, decl.name
                    ),
                    Some(role.span),
                ));
                continue;
            }
            let mut lowered = Role {
                name: role.name.clone(),
                actor: None,
                actor_ref: None,
            };
            if let Some(actor) = &role.actor {
                lowered.actor = Some(actor.clone());
                lowered.actor_ref = actor_ref(actor, actors);
                if !engine_common::actor_known(actor, actors) {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_ROLE_ACTOR} unknown actor '{}' on role '{}' in case '{}'",
                                actor, role.name, decl.name
                            ),
                            Some(role.span),
                        )
                        .with_help(if actors.is_empty() {
                            "no `.actor` models were provided"
                        } else {
                            "role bindings must name an actor declared in an imported `.actor` file"
                        })
                        .with_suggestion(actor, engine_common::actor_names(actors)),
                    );
                }
            }
            roles.push(lowered);
        }

        // The shared namespace (rule 5), collected before anything
        // resolves so criteria and conditions see the whole case.
        let names = collect_names(decl);

        // Rule 4 — case-file items: shared-namespace uniqueness, then type
        // resolution in the domain union.
        let mut case_file: Vec<CaseFileItem> = Vec::new();
        let mut lifecycles: Vec<Lifecycle> = Vec::new();
        for item in &decl.case_file {
            if names.plan_items.contains(&item.name)
                || case_file.iter().any(|seen| seen.name == item.name)
            {
                local.push(Diagnostic::error(
                    format!(
                        "{E_DUPLICATE_CASE_NAME} duplicate name '{}' in case '{}'",
                        item.name, decl.name
                    ),
                    Some(item.span),
                ));
            }
            let ty = lower::resolve_ddd_type(&item.type_ref, &packages, None, &mut local);
            let design = case_design_ref(&ty, designs);
            // CM2 — a non-root aggregate member is not an aggregate the case
            // can hold by identity: the #144 warning shape, naming the root.
            if let Some((_, member)) = designed(&ty, designs) {
                if member.is_aggregate_root == Some(false) {
                    let root = member
                        .aggregate
                        .as_ref()
                        .and_then(|membership| match &membership.root {
                            TypeRef::Class { name, .. } => Some(name.clone()),
                            _ => None,
                        })
                        .map(|root| format!("; hold its aggregate root '{root}' instead"))
                        .unwrap_or_default();
                    local.push(Diagnostic::warning(
                        format!(
                            "{E_CASE_FILE_NON_ROOT} case-file item '{}' in case '{}' holds \
                             a non-root aggregate member{root}",
                            item.name, decl.name
                        ),
                        Some(item.span),
                    ));
                }
            }
            lifecycles.push(Lifecycle::of(&item.name, &ty, designs));
            case_file.push(CaseFileItem {
                name: item.name.clone(),
                description: item.description.clone(),
                ty,
                multiplicity: ir_multiplicity(item.multiplicity.as_ref()),
                design,
            });
        }

        // Rule 10 — the synthetic case universe for `when` conditions (the
        // `.deploy` pattern): the case file as a class whose features are
        // the case-file items (typed by the imported domains), each plan
        // item as a class of boolean transition predicates, and the case
        // itself as the root class whose features reach both — so
        // `case_file.financials.size() > 0` and `VerifyBorrower.completed`
        // are plain feature navigation from `self`. No fake `Model` is
        // assembled.
        let mut types = engine_common::union_types(domains);
        let case_file_features: Vec<phero_ir::Feature> = case_file
            .iter()
            .map(|item| {
                phero_ir::Feature::new(
                    item.name.clone(),
                    phero_ir::FeatureKind::Attribute,
                    item.ty.clone(),
                    item.multiplicity,
                )
            })
            .collect();
        types.insert_class(
            "",
            "case_file",
            Vec::new(),
            case_file_features.clone(),
            Vec::new(),
        );
        for name in &names.plan_items {
            let predicates = PLAN_ITEM_TRANSITIONS
                .iter()
                .map(|(word, _)| {
                    phero_ir::Feature::new(
                        (*word).to_string(),
                        phero_ir::FeatureKind::Attribute,
                        TypeRef::Primitive(phero_ir::PrimitiveType::Boolean),
                        Multiplicity::REQUIRED,
                    )
                })
                .collect();
            types.insert_class("", name, Vec::new(), predicates, Vec::new());
        }
        // Rule 12 — the resolved decision tasks' outputs join the
        // synthetic universe so guards can reference them: a
        // single-output decision inserts an entry named by the decision
        // typed with its output type, a multi-output decision inserts a
        // class named by the decision whose fields are its named outputs.
        // Unresolved tasks (empty bucket, unknown service) contribute
        // nothing.
        let mut decision_outputs: Vec<phero_ir::Feature> = Vec::new();
        decision_output_features(
            &decl.plan_items,
            decisions,
            &mut types,
            &mut decision_outputs,
        );
        {
            let mut root_features: Vec<phero_ir::Feature> = case_file_features;
            root_features.push(phero_ir::Feature::new(
                "case_file".to_string(),
                phero_ir::FeatureKind::Attribute,
                TypeRef::Class {
                    package: String::new(),
                    name: "case_file".to_string(),
                },
                Multiplicity::REQUIRED,
            ));
            for name in &names.plan_items {
                root_features.push(phero_ir::Feature::new(
                    name.clone(),
                    phero_ir::FeatureKind::Attribute,
                    TypeRef::Class {
                        package: String::new(),
                        name: name.clone(),
                    },
                    Multiplicity::REQUIRED,
                ));
            }
            root_features.extend(decision_outputs);
            types.insert_class("", &decl.name, Vec::new(), root_features, Vec::new());
        }

        // The decision-service pool the `invokes` resolution and its
        // did-you-mean help read: the services of every provided model,
        // pooled union-wide (the rule-17 shape). An empty bucket leaves
        // the pool empty and the resolution unvalidated.
        let decision_pool: BTreeSet<String> = decisions
            .iter()
            .flat_map(|(_, model)| model.services.iter().map(|service| service.name.clone()))
            .collect();

        // Plan items, depth-first so children follow their parent stage in
        // the flat artifact graph. `seen` carries the plan-item names
        // already lowered, for the shared-namespace rule.
        let mut plan_items: Vec<PlanItem> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for item in &decl.plan_items {
            lower_plan_item(
                item,
                &decl.name,
                source,
                &roles,
                &names,
                &case_file,
                &lifecycles,
                &mut seen,
                &designs_by_alias,
                events,
                decisions,
                &decision_pool,
                &types,
                &mut plan_items,
                &mut local,
            );
        }

        // CM7 — the case version is a strict `MAJOR.MINOR.PATCH` (the
        // shared `.dmn` version shape), carried as written.
        let version = decl.version.as_ref().map(|(text, span)| {
            if crate::ddd::strict_version(text).is_none() {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_INVALID_CASE_VERSION} invalid version '{}' on case '{}'",
                            text, decl.name
                        ),
                        Some(*span),
                    )
                    .with_help("a case version is `MAJOR.MINOR.PATCH`, e.g. `version \"1.2.0\";`"),
                );
            }
            text.clone()
        });
        // CM4 — the case outcome's emissions, the outbox producer contract
        // whenever the case or a milestone emits, and the subscriptions its
        // bare `.evt` on-parts declare.
        let case_emits: Vec<phero_ir::ddd::EventRef> = decl
            .emits
            .iter()
            .filter_map(|name| emitted_event(name, "the case", &decl.name, events, &mut local))
            .collect();
        let emission = (!case_emits.is_empty()
            || plan_items.iter().any(|item| !item.emits.is_empty()))
        .then(phero_ir::ddd::EmissionContract::outbox);
        let subscriptions = case_subscriptions(&plan_items, events);
        // pherolang#463 — the start trigger: the aggregate event that starts
        // a case instance, resolved like a criterion on-part.
        let start = decl.start.as_ref().and_then(|start| {
            resolve_start(start, &decl.name, &case_file, &lifecycles, &mut local)
        });
        let mut lowered = CaseDef {
            name: decl.name.clone(),
            description: decl.description.clone(),
            version,
            start,
            requires: None,
            requires_ref: None,
            emits: case_emits,
            emission,
            subscriptions,
            roles,
            case_file,
            plan_items,
        };
        // CM3 — case authorization, over the lowered case and its spans.
        authorize_case(decl, &mut lowered, actors, &designs_by_alias, &mut local);
        model.cases.push(lowered);
    }

    // The decision companions name their `.dmn` contract by the import
    // **as written** in this case file (CM1): a host-independent identity,
    // where the bucket key is whatever path the host resolved.
    let as_written = |contract: &mut Option<String>| {
        if let Some(provided) = contract.as_ref() {
            if let Some(import) = imports
                .iter()
                .find(|import| crate::import_matches(&import.path, path, provided))
            {
                *contract = Some(import.path.clone());
            }
        }
    };
    for case in &mut model.cases {
        for reference in &mut case.emits {
            as_written(&mut reference.contract);
        }
        for subscription in &mut case.subscriptions {
            as_written(&mut subscription.event.contract);
        }
        for item in &mut case.plan_items {
            for reference in &mut item.emits {
                as_written(&mut reference.contract);
            }
        }
    }
    for case in &mut model.cases {
        for item in &mut case.plan_items {
            let Some(reference) = item
                .decision_task
                .as_mut()
                .and_then(|binding| binding.invokes_ref.as_mut())
            else {
                continue;
            };
            if let Some(contract) = &reference.contract {
                reference.contract = imports
                    .iter()
                    .find(|import| crate::import_matches(&import.path, path, contract))
                    .map(|import| import.path.clone())
                    .or_else(|| Some(contract.clone()));
            }
        }
    }
    pipeline::engine_finish(path, local, diags, model)
}

/// Resolves a case's `start on <item>.<trigger>;` member (pherolang#463):
/// the item is a case-file item holding an aggregate root **by identity**,
/// and the trigger is `create` (the case-file creation), a machine trigger,
/// or a domain event an operation acting on the aggregate emits — the
/// criterion on-part resolution ([`Lifecycle::on_part`]), reused. Anything
/// else is `E0631`.
fn resolve_start(
    start: &dsl::CmmnStart,
    case: &str,
    case_file: &[CaseFileItem],
    lifecycles: &[Lifecycle],
    local: &mut Vec<Diagnostic>,
) -> Option<phero_ir::cmmn::CaseStart> {
    let part = &start.on_part;
    let written = match &part.event {
        Some(word) => format!("{}.{word}", part.source),
        None => part.source.clone(),
    };
    let error = |help: String| {
        Diagnostic::error(
            format!("{E_INVALID_CASE_START} invalid start trigger '{written}' on case '{case}'"),
            Some(part.span),
        )
        .with_help(help)
    };
    let Some(word) = &part.event else {
        local.push(error(
            "a case starts on an event of a case-file item: `start on <item>.create;`, a \
             machine trigger, or an emitted domain event"
                .to_string(),
        ));
        return None;
    };
    let Some(item) = case_file
        .iter()
        .find(|candidate| candidate.name == part.source)
    else {
        let names: Vec<String> = case_file.iter().map(|item| item.name.clone()).collect();
        let help = format!(
            "'{}' is not a case-file item; {}",
            part.source,
            case_file_items_help(&names)
        );
        local.push(error(help).with_suggestion(&part.source, &names));
        return None;
    };
    if !item
        .design
        .as_ref()
        .is_some_and(|design| design.by_identity)
    {
        local.push(error(format!(
            "case-file item '{}' does not hold a designed aggregate root by identity; only an \
             aggregate's own events can start a case",
            item.name
        )));
        return None;
    }
    let lifecycle = lifecycles
        .iter()
        .find(|lifecycle| lifecycle.item == item.name);
    let on = if word == "create" {
        Some(OnPart::CaseFile {
            item: item.name.clone(),
            transition: CaseFileTransition::Create,
        })
    } else {
        lifecycle.and_then(|lifecycle| lifecycle.on_part(&item.name, word))
    };
    match on {
        Some(on) => Some(phero_ir::cmmn::CaseStart {
            item: item.name.clone(),
            on,
        }),
        None => {
            let mut vocabulary: BTreeSet<String> = BTreeSet::from(["create".to_string()]);
            if let Some(lifecycle) = lifecycle {
                vocabulary.extend(lifecycle.vocabulary());
            }
            let help = format!(
                "'{}' starts a case on: {}",
                item.name,
                vocabulary.iter().cloned().collect::<Vec<_>>().join(", ")
            );
            local.push(error(help).with_suggestion(word, &vocabulary));
            None
        }
    }
}

/// Collects the shared namespace of one case (rule 5): the case-file items
/// and the whole plan-item containment tree, depth-first.
fn collect_names(decl: &dsl::CmmnCase) -> CaseNames {
    fn walk(items: &[dsl::CmmnItemDecl], plan_items: &mut Vec<String>) {
        for item in items {
            plan_items.push(item.name.clone());
            if let dsl::CmmnItemKind::Stage { items } = &item.kind {
                walk(items, plan_items);
            }
        }
    }
    let mut plan_items = Vec::new();
    walk(&decl.plan_items, &mut plan_items);
    CaseNames {
        file_items: decl
            .case_file
            .iter()
            .map(|item| item.name.clone())
            .collect(),
        plan_items,
    }
}

/// The last `.`-segment of an authored qualified name: the rule-17
/// resolution key (`Underwriting.LoanAssessmentService` and the bare
/// `LoanAssessmentService` are the same service).
fn last_segment(authored: &str) -> &str {
    authored.rsplit('.').next().unwrap_or_default()
}

/// The decision-task diagnostics for a pinned reference (pherolang#154),
/// carrying the shared decision-link pin codes: the E0252/E0253/E0254
/// failure shapes (code included — one failure shape, one code, whichever
/// surface carries the reference) with the rule-17 help line, phrased on the task and
/// case the reference was declared in. A resolved or unknown reference
/// carries no pin diagnostic here (the unknown-name shape is the
/// caller's, unchanged).
fn decision_pin_diagnostics(
    clause: &dsl::CmmnInvoke,
    item_name: &str,
    case: &str,
    name: &str,
    resolution: &crate::ddd::DecisionResolution<'_>,
) -> Vec<Diagnostic> {
    let where_on = format!("on decision task '{item_name}' in case '{case}'");
    let pinned = match &clause.pin {
        Some(dsl::DddVersionPin::Exact(value)) => format!("version \"{value}\""),
        Some(dsl::DddVersionPin::Compatible) => "version compatible".to_string(),
        None => return Vec::new(),
    };
    match resolution {
        crate::ddd::DecisionResolution::VersionMiss { available, .. } => vec![Diagnostic::error(
            format!(
                "{E_PINNED_VERSION_NOT_AVAILABLE} decision service '{name}' is not provided at {pinned} {where_on}"
            ),
            Some(clause.span),
        )
        .with_help(crate::ddd::available_versions_help(available))],
        crate::ddd::DecisionResolution::Ambiguous { version, paths } => {
            let providers = paths
                .iter()
                .map(|path| format!("'{path}'"))
                .collect::<Vec<_>>()
                .join(", ");
            vec![Diagnostic::error(
                format!(
                    "{E_AMBIGUOUS_SERVICE_VERSION} decision service '{name}' at version \"{version}\" is ambiguous \
                     {where_on}: provided by {providers}"
                ),
                Some(clause.span),
            )
            .with_help(
                "keep one model per version in the provided bucket, or pin a version \
                 only one of them declares",
            )]
        }
        crate::ddd::DecisionResolution::NoUsableVersion => vec![Diagnostic::error(
            format!(
                "{E_NO_USABLE_SERVICE_VERSION} decision service '{name}' declares no usable version {where_on} \
                 (pinned {pinned})"
            ),
            Some(clause.span),
        )
        .with_help(
            "a `compatible` pin needs a model whose `version` metadata is strict \
             \"X.Y.Z\"; the models providing it declare none",
        )],
        crate::ddd::DecisionResolution::Resolved { .. }
        | crate::ddd::DecisionResolution::Unknown => Vec::new(),
    }
}

/// Gathers the output features of every resolved `decision` plan item in
/// the containment tree (rule 12): a **single-output** decision
/// contributes a feature named by the decision typed with its output
/// type; a **multi-output** decision inserts a class named by the decision
/// (its named outputs as features) and contributes a feature of that
/// class. Resolution is by the `invokes` clause's last segment over the
/// provided decision models; unresolved tasks contribute nothing. The
/// features join the synthetic case universe's root class — the
/// `insert_class`/`merge` discipline, never a fake `Model`.
fn decision_output_features(
    items: &[dsl::CmmnItemDecl],
    decisions: &[(String, DmnModel)],
    types: &mut phero_expr::DomainTypes,
    features: &mut Vec<phero_ir::Feature>,
) {
    for item in items {
        if let dsl::CmmnItemKind::Stage { items } = &item.kind {
            decision_output_features(items, decisions, types, features);
        }
        if !matches!(item.kind, dsl::CmmnItemKind::Decision) {
            continue;
        }
        let Some(invokes) = &item.invokes else {
            continue;
        };
        // Resolution honors the clause's `version` pin (pherolang#154) — a
        // task pinned to a version that does not resolve contributes
        // nothing, exactly like an unresolved name.
        let (model, service) = match crate::ddd::resolve_decision_service(
            &invokes.service,
            invokes.pin.as_ref(),
            decisions,
        ) {
            crate::ddd::DecisionResolution::Resolved { model, service, .. } => (model, service),
            _ => continue,
        };
        for output in &service.outputs {
            let Some(decision) = model
                .decisions
                .iter()
                .find(|decision| decision.name == *output)
            else {
                continue;
            };
            if decision.outputs.len() == 1 {
                features.push(phero_ir::Feature::new(
                    decision.name.clone(),
                    phero_ir::FeatureKind::Attribute,
                    decision.outputs[0].type_ref.clone(),
                    Multiplicity::REQUIRED,
                ));
            } else {
                let fields = decision
                    .outputs
                    .iter()
                    .map(|output| {
                        phero_ir::Feature::new(
                            output.name.clone(),
                            phero_ir::FeatureKind::Attribute,
                            output.type_ref.clone(),
                            Multiplicity::REQUIRED,
                        )
                    })
                    .collect();
                types.insert_class("", &decision.name, Vec::new(), fields, Vec::new());
                features.push(phero_ir::Feature::new(
                    decision.name.clone(),
                    phero_ir::FeatureKind::Attribute,
                    TypeRef::Class {
                        package: String::new(),
                        name: decision.name.clone(),
                    },
                    Multiplicity::REQUIRED,
                ));
            }
        }
    }
}

/// One value a decision task's bound inputs supply: its name, its type,
/// and where it comes from (the case-file item itself, or a feature of a
/// class-typed item).
struct Supplied {
    name: String,
    ty: TypeRef,
    source: String,
    /// The supplying case-file item.
    item: String,
    /// The feature of the item that supplies it, when not the item itself.
    path: Option<String>,
}

/// The resolved mappings of a decision task (pherolang#467): where each
/// service input comes from and where each output lands.
#[derive(Default)]
struct BindingSources {
    inputs: Vec<ParameterSource>,
    outputs: Vec<ParameterSource>,
}

/// The shape of one service output: a single-output decision is a typed
/// value; a multi-output decision is a record of typed components.
enum OutputShape<'a> {
    Single(&'a str, &'a TypeRef),
    Record(&'a str, &'a [phero_ir::dmn::Output]),
}

/// `true` when a value of type `found` satisfies a slot of type
/// `expected`: equal references, or two numeric primitives (FEEL has one
/// `number` type, so the domain's integer and floating primitives all
/// cross the boundary).
fn binding_compatible(expected: &TypeRef, found: &TypeRef) -> bool {
    match (expected, found) {
        (TypeRef::Primitive(left), TypeRef::Primitive(right)) => {
            left == right || (left.is_numeric() && right.is_numeric())
        }
        _ => expected == found,
    }
}

/// A type's diagnostic spelling: the lowercase primitive (`int`, `string`)
/// or the bare declared name (`Ticket`).
fn type_label(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        TypeRef::Class { name, .. }
        | TypeRef::Enum { name, .. }
        | TypeRef::Datatype { name, .. }
        | TypeRef::Interface { name, .. }
        | TypeRef::Vocabulary { name, .. } => name.clone(),
    }
}

/// The features of a class-typed reference, inherited ones included
/// (supertypes first, each class once), from the case universe's domain
/// index. Empty for every other type.
fn class_features(ty: &TypeRef, types: &phero_expr::DomainTypes) -> Vec<phero_ir::Feature> {
    fn walk(
        package: &str,
        name: &str,
        types: &phero_expr::DomainTypes,
        seen: &mut BTreeSet<(String, String)>,
        out: &mut Vec<phero_ir::Feature>,
    ) {
        if !seen.insert((package.to_string(), name.to_string())) {
            return;
        }
        let Some(info) = types.class(package, name) else {
            return;
        };
        for parent in &info.extends {
            if let TypeRef::Class { package, name } = parent {
                walk(package, name, types, seen, out);
            }
        }
        out.extend(info.features.iter().cloned());
    }
    let mut out = Vec::new();
    if let TypeRef::Class { package, name } = ty {
        walk(package, name, types, &mut BTreeSet::new(), &mut out);
    }
    out
}

/// Rule 13 (pherolang#430) — a resolved decision task's bindings agree with
/// the service's declared types, structurally:
///
/// - **inputs** — every service input is supplied by a bound input item:
///   an item of the same name, or a same-named feature of a class-typed
///   item, of a compatible type ([`binding_compatible`]);
/// - **outputs** — every bound output item matches one service output: a
///   single-output decision of a compatible type, or a multi-output
///   decision whose components cover the item class's features (every
///   feature has a same-named, compatible component).
///
/// Unknown bindings (rule 11's E0606) and service inputs whose type the
/// model does not declare are skipped — they were reported, or are not
/// this rule's to judge. The agreeing bindings are recorded in `sources`
/// (pherolang#467).
#[allow(clippy::too_many_arguments)]
fn decision_binding_diagnostics(
    item: &dsl::CmmnItemDecl,
    clause: &dsl::CmmnInvoke,
    case: &str,
    case_file: &[CaseFileItem],
    model: &DmnModel,
    service: &phero_ir::dmn::DecisionService,
    types: &phero_expr::DomainTypes,
    sources: &mut BindingSources,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let file_item = |name: &str| case_file.iter().find(|candidate| candidate.name == name);

    // What the bound inputs supply.
    let mut supplied: Vec<Supplied> = Vec::new();
    for bound in &item.inputs {
        let Some(file_item) = file_item(&bound.text) else {
            continue;
        };
        supplied.push(Supplied {
            name: file_item.name.clone(),
            ty: file_item.ty.clone(),
            source: format!("'{}'", file_item.name),
            item: file_item.name.clone(),
            path: None,
        });
        for feature in class_features(&file_item.ty, types) {
            supplied.push(Supplied {
                source: format!("'{}.{}'", file_item.name, feature.name),
                item: file_item.name.clone(),
                path: Some(feature.name.clone()),
                name: feature.name,
                ty: feature.type_,
            });
        }
    }
    for input in &service.inputs {
        let expected = match model.inputs.iter().find(|declared| declared.name == *input) {
            Some(declared) => &declared.type_ref,
            None => match model
                .decisions
                .iter()
                .find(|decision| decision.name == *input)
                .filter(|decision| decision.outputs.len() == 1)
            {
                Some(decision) => &decision.outputs[0].type_ref,
                None => continue,
            },
        };
        let named: Vec<&Supplied> = supplied
            .iter()
            .filter(|value| value.name == *input)
            .collect();
        if let Some(value) = named
            .iter()
            .find(|value| binding_compatible(expected, &value.ty))
        {
            sources.inputs.push(ParameterSource {
                parameter: input.clone(),
                item: value.item.clone(),
                path: value.path.clone(),
            });
            continue;
        }
        let help = match named.first() {
            Some(value) => format!(
                "{} supplies '{input}' as {}, but the service expects {}",
                value.source,
                type_label(&value.ty),
                type_label(expected)
            ),
            None => {
                let candidates: BTreeSet<String> =
                    supplied.iter().map(|value| value.name.clone()).collect();
                match phero_diagnostics::did_you_mean_adaptive(input, &candidates) {
                    Some(suggestion) => format!(
                        "did you mean '{suggestion}'? bind a case-file item named '{input}' of \
                         type {}, or one whose class has that feature",
                        type_label(expected)
                    ),
                    None => format!(
                        "bind a case-file item named '{input}' of type {}, or one whose class \
                         has that feature",
                        type_label(expected)
                    ),
                }
            }
        };
        diagnostics.push(
            Diagnostic::error(
                format!(
                    "{E_DECISION_INPUT_UNSUPPLIED} decision input '{input}' of service '{}' is \
                     not supplied by the bound inputs on decision task '{}' in case '{case}'",
                    service.name, item.name
                ),
                Some(clause.span),
            )
            .with_help(help),
        );
    }

    // What the service outputs.
    let shapes: Vec<OutputShape<'_>> = service
        .outputs
        .iter()
        .filter_map(|output| {
            model
                .decisions
                .iter()
                .find(|decision| decision.name == *output)
        })
        .map(|decision| match decision.outputs.as_slice() {
            [single] => OutputShape::Single(&decision.name, &single.type_ref),
            components => OutputShape::Record(&decision.name, components),
        })
        .collect();
    for bound in &item.outputs {
        let Some(file_item) = file_item(&bound.text) else {
            continue;
        };
        let features = class_features(&file_item.ty, types);
        let matched = shapes.iter().find(|shape| match shape {
            OutputShape::Single(_, ty) => binding_compatible(&file_item.ty, ty),
            OutputShape::Record(_, components) => {
                !features.is_empty()
                    && features.iter().all(|feature| {
                        components.iter().any(|component| {
                            component.name == feature.name
                                && binding_compatible(&feature.type_, &component.type_ref)
                        })
                    })
            }
        });
        if let Some(shape) = matched {
            let (OutputShape::Single(decision, _) | OutputShape::Record(decision, _)) = shape;
            sources.outputs.push(ParameterSource {
                parameter: (*decision).to_string(),
                item: file_item.name.clone(),
                path: None,
            });
            continue;
        }
        let described: Vec<String> = shapes
            .iter()
            .map(|shape| match shape {
                OutputShape::Single(name, ty) => format!("{name} ({})", type_label(ty)),
                OutputShape::Record(name, components) => format!(
                    "{name} {{{}}}",
                    components
                        .iter()
                        .map(|component| format!(
                            "{}: {}",
                            component.name,
                            type_label(&component.type_ref)
                        ))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            })
            .collect();
        let help = if described.is_empty() {
            format!("service '{}' declares no outputs", service.name)
        } else {
            format!(
                "the service outputs: {}; bind an item of a single output's type, or of a \
                 class whose features a multi-output decision's components cover",
                described.join(", ")
            )
        };
        diagnostics.push(
            Diagnostic::error(
                format!(
                    "{E_DECISION_OUTPUT_UNMATCHED} decision output '{}' ({}) on decision task \
                     '{}' in case '{case}' matches no output of service '{}'",
                    file_item.name,
                    type_label(&file_item.ty),
                    item.name,
                    service.name
                ),
                Some(bound.span),
            )
            .with_help(help),
        );
    }
    diagnostics
}

/// The fallback help for an unknown case-file item reference: the declared
/// items, for when no suggestion replaces it.
fn case_file_items_help(file_items: &[String]) -> String {
    let candidates: BTreeSet<String> = file_items.iter().cloned().collect();
    if candidates.is_empty() {
        "the case declares no case-file items".to_string()
    } else {
        format!(
            "the case declares: {}",
            candidates.iter().cloned().collect::<Vec<_>>().join(", ")
        )
    }
}

/// The fallback help for an unknown decision service: the declared set, or
/// the empty-vocabulary wording, for when no suggestion replaces it.
fn decision_services_help(declared: &BTreeSet<String>) -> String {
    if declared.is_empty() {
        "the decision models declare no decision services".to_string()
    } else {
        format!(
            "the decision models declare: {}",
            declared.iter().cloned().collect::<Vec<_>>().join(", ")
        )
    }
}

/// Lowers one plan item (and, for stages, its children) into the artifact,
/// running the kind checks (rule 6), the execute resolution (rule 7), the
/// decision-task resolution (rules 11 and 12), and the criterion
/// resolution + `when` typing (rules 9 and 10).
#[allow(clippy::too_many_arguments)]
fn lower_plan_item(
    item: &dsl::CmmnItemDecl,
    case: &str,
    source: &str,
    roles: &[Role],
    names: &CaseNames,
    case_file: &[CaseFileItem],
    lifecycles: &[Lifecycle],
    seen: &mut Vec<String>,
    designs_by_alias: &[(&str, &DddModel)],
    events: &[(String, EventModel)],
    decisions: &[(String, DmnModel)],
    decision_pool: &BTreeSet<String>,
    types: &phero_expr::DomainTypes,
    out: &mut Vec<PlanItem>,
    local: &mut Vec<Diagnostic>,
) {
    // Rule 5 — plan-item names join the shared namespace exactly once.
    engine_common::register_unique(
        seen,
        &item.name,
        item.span,
        format!(
            "{E_DUPLICATE_CASE_NAME} duplicate name '{}' in case '{}'",
            item.name, case
        ),
        None,
        local,
    );

    // Rule 8 — discretionary planning is a task/service concept.
    if item.discretionary && matches!(item.kind, dsl::CmmnItemKind::Milestone) {
        local.push(Diagnostic::error(
            format!(
                "{E_MISPLACED_CLAUSE} plan item '{}' in case '{}' cannot be discretionary",
                item.name, case
            ),
            Some(item.span),
        ));
    }

    // Body clauses, validated per kind (rule 6: only human tasks carry a
    // performer; rule 7: only service tasks execute an operation). The
    // clauses parse wherever they were written; placement is validated
    // here so a stray clause is a diagnosed error, never a silent drop.
    let performer = item.performer.clone();
    let execute = item.execute.clone();
    if let Some((role, span)) = &performer {
        if !matches!(item.kind, dsl::CmmnItemKind::Task) {
            local.push(Diagnostic::error(
                format!(
                    "{E_MISPLACED_CLAUSE} plan item '{}' in case '{}' cannot have a performer",
                    item.name, case
                ),
                Some(*span),
            ));
        } else if !roles.iter().any(|known| &known.name == role) {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNKNOWN_PERFORMER_ROLE} unknown role '{}' on task '{}' in case '{}'",
                        role, item.name, case
                    ),
                    Some(*span),
                )
                .with_help("declare the role in the case's `roles` block")
                .with_suggestion(role, roles.iter().map(|role| &role.name)),
            );
        }
    }
    if execute.is_some() && !matches!(item.kind, dsl::CmmnItemKind::Service) {
        local.push(Diagnostic::error(
            format!(
                "{E_MISPLACED_CLAUSE} plan item '{}' in case '{}' cannot execute an operation",
                item.name, case
            ),
            Some(item.span),
        ));
    }

    // pherolang#464 — timers: only a timer carries `after`/`repeat`; a timer
    // needs a valid ISO-8601 duration and a positive repeat count, and — an
    // event listener — carries no criteria or control flags.
    let timer = timer_def(item, case, local);

    // Rule 11 — decision-task clauses: only a decision task invokes a
    // decision service (the execute-on-service precedent), and only a
    // decision task declares the `inputs`/`outputs` name lists. A stray
    // clause is a diagnosed error, never a silent drop.
    if item.invokes.is_some() && !matches!(item.kind, dsl::CmmnItemKind::Decision) {
        local.push(Diagnostic::error(
            format!(
                "{E_MISPLACED_CLAUSE} plan item '{}' in case '{}' cannot invoke a decision service",
                item.name, case
            ),
            Some(item.span),
        ));
    }
    if (!item.inputs.is_empty() || !item.input_bindings.is_empty())
        && !matches!(
            item.kind,
            dsl::CmmnItemKind::Decision | dsl::CmmnItemKind::Service
        )
    {
        local.push(Diagnostic::error(
            format!(
                "{E_MISPLACED_CLAUSE} plan item '{}' in case '{}' cannot declare decision inputs",
                item.name, case
            ),
            Some(item.span),
        ));
    }
    if !item.outputs.is_empty() && !matches!(item.kind, dsl::CmmnItemKind::Decision) {
        local.push(Diagnostic::error(
            format!(
                "{E_MISPLACED_CLAUSE} plan item '{}' in case '{}' cannot declare decision outputs",
                item.name, case
            ),
            Some(item.span),
        ));
    }

    // Rule 11 — the decision binding: every decision task carries one
    // `invokes` clause; the qualified name resolves by its **last
    // segment** (the rule-17 convention: `model.Service` and the bare
    // `Service` are the same service) union-wide against the provided
    // decision models' services. An empty bucket lowers the clause
    // unvalidated (the plain-`compile_ddd_str` records-names-unvalidated
    // precedent); a non-empty bucket with an unknown service errors with
    // the did-you-mean help over the declared set. Every `inputs`/`outputs`
    // name must be a declared case-file item of the same case (the
    // execute-binding existence bar).
    let mut lowered_decision: Option<DecisionTaskBinding> = None;
    let mut invokes_ref: Option<phero_ir::ddd::DecisionRef> = None;
    let mut decision_sources = BindingSources::default();
    if matches!(item.kind, dsl::CmmnItemKind::Decision) {
        for binding in &item.input_bindings {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_UNBOUND_SERVICE_PARAMETER} input binding '{}' on decision task '{}' \
                         in case '{case}' does not resolve",
                        binding_text(binding),
                        item.name
                    ),
                    Some(binding.span),
                )
                .with_help("decision inputs bind by name: list the case-file item itself"),
            );
        }
        for name in item
            .inputs
            .iter()
            .map(|name| ("input", name))
            .chain(item.outputs.iter().map(|name| ("output", name)))
        {
            if !names.is_file_item(&name.1.text) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_UNKNOWN_DECISION_BINDING} unknown {} '{}' on decision task '{}' in case '{}'",
                            name.0, name.1.text, item.name, case
                        ),
                        Some(name.1.span),
                    )
                    .with_help(case_file_items_help(&names.file_items))
                    .with_suggestion(&name.1.text, &names.file_items),
                );
            }
        }
        let authored = item.invokes.as_ref().map(|clause| clause.service.clone());
        if let Some(clause) = &item.invokes {
            let name = last_segment(&clause.service);
            if !decisions.is_empty() {
                // The shared resolver (pherolang#154): the pin rides with
                // the reference, and a pinned failure mode gets the
                // exact-message mirror of the `.ddd` pin codes. The
                // unknown-name shape stays the plain one.
                let resolution = crate::ddd::resolve_decision_service(
                    &clause.service,
                    clause.pin.as_ref(),
                    decisions,
                );
                match &resolution {
                    crate::ddd::DecisionResolution::Unknown => {
                        if !decision_pool.contains(name) {
                            local.push(
                                Diagnostic::error(
                                    format!(
                                        "{E_UNKNOWN_DECISION_SERVICE} unknown decision service '{}' on decision task '{}' in case '{}'",
                                        name, item.name, case
                                    ),
                                    Some(clause.span),
                                )
                                .with_help(decision_services_help(decision_pool))
                                .with_suggestion(name, decision_pool),
                            );
                        }
                    }
                    // Rule 13 — the resolved service's declared input and
                    // output types agree with the bound case-file items
                    // (pherolang#430).
                    crate::ddd::DecisionResolution::Resolved {
                        model,
                        service,
                        path,
                    } => {
                        // The resolved companion (CM1): the shared
                        // decision-reference shape the `.ddd` links carry.
                        let mut reference = phero_ir::ddd::DecisionRef::new(name);
                        reference.contract = Some(path.to_string());
                        reference.version = crate::ddd::declared_version(model).map(str::to_string);
                        invokes_ref = Some(reference);
                        local.extend(decision_binding_diagnostics(
                            item,
                            clause,
                            case,
                            case_file,
                            model,
                            service,
                            types,
                            &mut decision_sources,
                        ));
                    }
                    other => local.extend(decision_pin_diagnostics(
                        clause, &item.name, case, name, other,
                    )),
                }
            }
        } else {
            local.push(Diagnostic::error(
                format!(
                    "{E_MISSING_INVOKES} decision task '{}' in case '{}' does not declare an invokes clause",
                    item.name, case
                ),
                Some(item.span),
            ));
        }
        lowered_decision = Some(DecisionTaskBinding {
            invokes: authored.unwrap_or_default(),
            pin: item
                .invokes
                .as_ref()
                .and_then(|clause| clause.pin.as_ref())
                .map(crate::ddd::lower_version_pin),
            inputs: item.inputs.iter().map(|name| name.text.clone()).collect(),
            outputs: item.outputs.iter().map(|name| name.text.clone()).collect(),
            invokes_ref,
            input_sources: decision_sources.inputs,
            output_targets: decision_sources.outputs,
        });
    }

    // Rule 7 — the execute binding resolves through the aliased design
    // (the use-case `realizes` rule), and every service must carry one.
    let mut lowered_execute: Option<String> = None;
    let mut execute_ref: Option<OperationRef> = None;
    let mut parameters: Vec<ParameterSource> = Vec::new();
    if matches!(item.kind, dsl::CmmnItemKind::Service) {
        if let Some(clause) = &execute {
            let reference = format!("{}.{}.{}", clause.alias, clause.service, clause.operation);
            match designs_by_alias
                .iter()
                .find(|(alias, _)| *alias == clause.alias)
            {
                None => {
                    local.push(
                        Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_DESIGN_ALIAS} unknown design alias '{}' in case '{}'",
                                clause.alias, case
                            ),
                            Some(clause.span),
                        )
                        .with_help(format!(
                            "add `import \"<design>.ddd\" as {}` to the imports",
                            clause.alias
                        ))
                        .with_suggestion(
                            &clause.alias,
                            designs_by_alias.iter().map(|(alias, _)| alias),
                        ),
                    );
                }
                Some((_, design)) => {
                    let services: Vec<&phero_ir::ddd::Service> = design
                        .modules
                        .iter()
                        .flat_map(|module| &module.services)
                        .filter(|service| service.name == clause.service)
                        .collect();
                    match services.len() {
                        0 => {
                            local.push(Diagnostic::error(
                                format!(
                                    "{E_UNKNOWN_EXECUTE_SERVICE} unknown service '{}' in design '{}' (case '{}')",
                                    clause.service, clause.alias, case
                                ),
                                Some(clause.span),
                            )
                            .with_suggestion(&clause.service, engine_common::service_names(design)));
                        }
                        1 => {
                            if let Some(operation) = services[0]
                                .operations
                                .iter()
                                .find(|operation| operation.name == clause.operation)
                            {
                                execute_ref =
                                    operation_ref(design, &clause.service, &clause.operation);
                                // pherolang#465 — an abstract operation gives
                                // the task nothing to run.
                                if operation.delegation.is_none()
                                    && operation.bodies.is_empty()
                                    && operation.body_receiver.is_none()
                                {
                                    local.push(
                                        Diagnostic::warning(
                                            format!(
                                                "{E_EXECUTE_ABSTRACT_OPERATION} service task '{}' \
                                                 in case '{case}' executes '{}.{}', which has no \
                                                 body or delegation",
                                                item.name, clause.service, clause.operation
                                            ),
                                            Some(clause.span),
                                        )
                                        .with_help(
                                            "give the operation an orchestration body or a \
                                             delegation in the design, or execute one that has \
                                             one",
                                        ),
                                    );
                                }
                                parameters = bind_service_parameters(
                                    item,
                                    &format!("{}.{}", clause.service, clause.operation),
                                    operation,
                                    case,
                                    case_file,
                                    types,
                                    local,
                                );
                            } else {
                                local.push(Diagnostic::error(
                                    format!(
                                        "{E_UNKNOWN_EXECUTE_OPERATION} unknown operation '{}' on service '{}' in design '{}' (case '{}')",
                                        clause.operation, clause.service, clause.alias, case
                                    ),
                                    Some(clause.span),
                                )
                                .with_suggestion(
                                    &clause.operation,
                                    services[0].operations.iter().map(|operation| &operation.name),
                                ));
                            }
                        }
                        _ => {
                            local.push(Diagnostic::error(
                                format!(
                                    "{E_AMBIGUOUS_EXECUTE_SERVICE} ambiguous service '{}' in design '{}' (case '{}')",
                                    clause.service, clause.alias, case
                                ),
                                Some(clause.span),
                            ));
                        }
                    }
                }
            }
            lowered_execute = Some(reference);
        } else {
            local.push(Diagnostic::error(
                format!(
                    "{E_MISSING_EXECUTE} service '{}' in case '{}' does not declare an execute binding",
                    item.name, case
                ),
                Some(item.span),
            ));
            lowered_execute = Some(String::new());
        }
    }

    // CM4 — `emits` belongs on milestones (and on the case itself); each
    // name resolves to exactly one imported `.evt` contract's event.
    let mut lowered_emits = Vec::new();
    if !item.emits.is_empty() && !matches!(item.kind, dsl::CmmnItemKind::Milestone) {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_MISPLACED_EMITS} plan item '{}' in case '{}' cannot emit events",
                    item.name, case
                ),
                Some(item.span),
            )
            .with_help("`emits` belongs on a milestone (reached) or on the case (completed)"),
        );
    } else {
        for name in &item.emits {
            if let Some(reference) = emitted_event(
                name,
                &format!("milestone '{}'", item.name),
                case,
                events,
                local,
            ) {
                lowered_emits.push(reference);
            }
        }
    }

    // Rule 9 — criteria: milestones carry no exit criteria, every on-part
    // resolves, and `when` conditions type-check boolean against the
    // synthetic case universe.
    let mut entry: Vec<Criterion> = Vec::new();
    let mut exit: Vec<Criterion> = Vec::new();
    if matches!(item.kind, dsl::CmmnItemKind::Milestone) && !item.exit.is_empty() {
        local.push(Diagnostic::error(
            format!(
                "{E_MILESTONE_EXIT_CRITERIA} milestone '{}' in case '{}' cannot have exit criteria",
                item.name, case
            ),
            Some(item.span),
        ));
    }
    for (criterion, is_exit) in item
        .entry
        .iter()
        .map(|c| (c, false))
        .chain(item.exit.iter().map(|c| (c, true)))
    {
        let mut on_parts: Vec<OnPart> = Vec::new();
        for part in &criterion.on_parts {
            match &part.event {
                Some(word) => {
                    // Dotted: a plan item's standard event or a case-file
                    // item's transition.
                    if names.known(&part.source) {
                        if names.is_file_item(&part.source) {
                            match CASE_FILE_TRANSITIONS
                                .iter()
                                .find(|(known, _)| known == word)
                            {
                                Some((_, transition)) => {
                                    on_parts.push(OnPart::CaseFile {
                                        item: part.source.clone(),
                                        transition: *transition,
                                    });
                                }
                                // CM2 — the referenced aggregate's own
                                // lifecycle: a machine transition, then a
                                // domain event its operations emit.
                                None => match lifecycles
                                    .iter()
                                    .find(|lifecycle| lifecycle.item == part.source)
                                    .and_then(|lifecycle| lifecycle.on_part(&part.source, word))
                                {
                                    Some(on_part) => on_parts.push(on_part),
                                    None => {
                                        let mut vocabulary: BTreeSet<String> =
                                            CASE_FILE_TRANSITIONS
                                                .iter()
                                                .map(|(known, _)| known.to_string())
                                                .collect();
                                        if let Some(lifecycle) = lifecycles
                                            .iter()
                                            .find(|lifecycle| lifecycle.item == part.source)
                                        {
                                            vocabulary.extend(lifecycle.vocabulary());
                                        }
                                        let help = format!(
                                            "'{}' reacts to: {}",
                                            part.source,
                                            vocabulary
                                                .iter()
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        );
                                        local.push(
                                            Diagnostic::error(
                                                format!(
                                                    "{E_UNKNOWN_TRANSITION} unknown transition '{}' on case-file item '{}' in case '{}'",
                                                    word, part.source, case
                                                ),
                                                Some(part.span),
                                            )
                                            .with_help(help)
                                            .with_suggestion(word, &vocabulary),
                                        );
                                    }
                                },
                            }
                        } else {
                            match PLAN_ITEM_TRANSITIONS
                                .iter()
                                .find(|(known, _)| known == word)
                            {
                                Some((_, event)) => {
                                    on_parts.push(OnPart::Item {
                                        item: part.source.clone(),
                                        event: *event,
                                    });
                                }
                                None => local.push(Diagnostic::error(
                                    format!(
                                        "{E_UNKNOWN_TRANSITION} unknown transition '{}' on plan item '{}' in case '{}'",
                                        word, part.source, case
                                    ),
                                    Some(part.span),
                                )
                                .with_suggestion(word, PLAN_ITEM_TRANSITIONS.iter().map(|(known, _)| known))),
                            }
                        }
                    } else {
                        local.push(Diagnostic::error(
                            format!(
                                "{E_UNKNOWN_ON_PART_SOURCE} unknown plan item or case-file item '{}' in case '{}'",
                                part.source, case
                            ),
                            Some(part.span),
                        )
                        .with_suggestion(&part.source, names.plan_items.iter().chain(&names.file_items)));
                    }
                }
                None => {
                    // Bare: an event of an imported `.evt` contract.
                    let matches: Vec<&EventModel> = events
                        .iter()
                        .filter(|(_, model)| {
                            model.events.iter().any(|event| event.name == part.source)
                        })
                        .map(|(_, model)| model)
                        .collect();
                    match matches.len() {
                        0 => {
                            local.push(
                                Diagnostic::error(
                                    format!(
                                        "{E_UNKNOWN_CASE_EVENT} unknown event '{}' in case '{}'",
                                        part.source, case
                                    ),
                                    Some(part.span),
                                )
                                .with_help(if events.is_empty() {
                                    "no `.evt` models were provided"
                                } else {
                                    "bare on-parts must name an event declared in an imported `.evt` file"
                                })
                                .with_suggestion(&part.source, engine_common::event_names(events)),
                            );
                        }
                        1 => on_parts.push(OnPart::Event(part.source.clone())),
                        _ => {
                            local.push(Diagnostic::error(
                                format!(
                                    "{E_AMBIGUOUS_CASE_EVENT} ambiguous event '{}' in case '{}'",
                                    part.source, case
                                ),
                                Some(part.span),
                            ));
                        }
                    }
                }
            }
        }
        let when = criterion
            .when
            .and_then(|span| check_when(span, source, case, &item.name, types, local));
        let lowered = Criterion { on_parts, when };
        if is_exit {
            exit.push(lowered);
        } else {
            entry.push(lowered);
        }
    }

    let kind = match &item.kind {
        dsl::CmmnItemKind::Task => PlanItemKind::Task(TaskDef {
            performer: performer.map(|(role, _)| role),
        }),
        dsl::CmmnItemKind::Service => PlanItemKind::Service(ServiceDef {
            execute: lowered_execute.unwrap_or_default(),
            execute_ref,
            parameters,
        }),
        // A decision task lowers as a performer-less task carrying the
        // `decision_task` binding — the kind vocabulary stays at four
        // shapes and the binding is the additive discriminator.
        dsl::CmmnItemKind::Decision => PlanItemKind::Task(TaskDef { performer: None }),
        dsl::CmmnItemKind::Milestone => PlanItemKind::Milestone,
        dsl::CmmnItemKind::Timer => PlanItemKind::Timer(timer.unwrap_or(TimerDef {
            duration: String::new(),
            repeat: None,
        })),
        dsl::CmmnItemKind::Stage { items } => PlanItemKind::Stage(StageBody {
            children: items.iter().map(|child| child.name.clone()).collect(),
        }),
    };

    let control = (item.required || item.auto || item.repeats).then(|| ControlRules {
        required: item.required,
        manual_activation: item.auto.then_some(false),
        repetition: item.repeats,
    });

    // Depth-first order: a stage lands in the flat graph before its
    // children, so consumers read the containment tree the way the source
    // declares it.
    out.push(PlanItem {
        name: item.name.clone(),
        description: item.description.clone(),
        kind,
        entry,
        exit,
        control,
        planning: if item.discretionary {
            PlanningMode::Manual
        } else {
            PlanningMode::None
        },
        decision_task: lowered_decision,
        requires: None,
        requires_ref: None,
        emits: lowered_emits,
    });

    if let dsl::CmmnItemKind::Stage { items } = &item.kind {
        for child in items {
            lower_plan_item(
                child,
                case,
                source,
                roles,
                names,
                case_file,
                lifecycles,
                seen,
                designs_by_alias,
                events,
                decisions,
                decision_pool,
                types,
                out,
                local,
            );
        }
    }
}

/// An `inputs` binding entry as written (`cents = requested_cents`).
fn binding_text(binding: &dsl::CmmnInputBinding) -> String {
    let mut target = binding.item.text.clone();
    for segment in &binding.path {
        target.push('.');
        target.push_str(&segment.text);
    }
    format!("{} = {target}", binding.parameter.text)
}

/// Binds a service task's executed operation parameters to case-file items
/// (pherolang#467), in parameter order: an explicit
/// `<parameter> = <item>(.<feature>)*` entry first, then a candidate item
/// named like the parameter, then a unique same-named feature of a
/// class-typed candidate — each of a compatible type (a DTO-typed parameter
/// binds by name alone). The candidates are the `inputs` list's bare items,
/// or every case-file item when it lists none.
///
/// With an `inputs` clause the binding is checked: every parameter must
/// bind and every entry resolve (`E0634`). Without one it is best-effort —
/// the by-name convention made model data — and lowers only when every
/// parameter binds (complete or nothing, never a partial mapping).
fn bind_service_parameters(
    item: &dsl::CmmnItemDecl,
    operation_name: &str,
    operation: &phero_ir::ddd::ServiceOperation,
    case: &str,
    case_file: &[CaseFileItem],
    types: &phero_expr::DomainTypes,
    local: &mut Vec<Diagnostic>,
) -> Vec<ParameterSource> {
    let checked = !item.inputs.is_empty() || !item.input_bindings.is_empty();
    let mut problems: Vec<Diagnostic> = Vec::new();
    let file_item = |name: &str| case_file.iter().find(|candidate| candidate.name == name);
    let compatible = |param: &phero_ir::ddd::DddParam, found: &TypeRef| match &param.type_ {
        phero_ir::ddd::DddTypeRef::Domain(expected) => binding_compatible(expected, found),
        phero_ir::ddd::DddTypeRef::Dto { .. } => true,
    };
    let unresolved = |text: String, span: Span, help: String| {
        Diagnostic::error(
            format!(
                "{E_UNBOUND_SERVICE_PARAMETER} input binding '{text}' on service task '{}' in \
                 case '{case}' does not resolve",
                item.name
            ),
            Some(span),
        )
        .with_help(help)
    };
    let names: Vec<String> = case_file.iter().map(|item| item.name.clone()).collect();
    for bare in &item.inputs {
        if file_item(&bare.text).is_none() {
            problems.push(
                unresolved(bare.text.clone(), bare.span, case_file_items_help(&names))
                    .with_suggestion(&bare.text, &names),
            );
        }
    }
    let candidates: Vec<&CaseFileItem> = if item.inputs.is_empty() {
        case_file.iter().collect()
    } else {
        item.inputs
            .iter()
            .filter_map(|bare| file_item(&bare.text))
            .collect()
    };

    let mut bound: Vec<ParameterSource> = Vec::new();
    for binding in &item.input_bindings {
        let text = binding_text(binding);
        let Some(param) = operation
            .params
            .iter()
            .find(|param| param.name == binding.parameter.text)
        else {
            let declared: Vec<&str> = operation.params.iter().map(|p| p.name.as_str()).collect();
            problems.push(
                unresolved(
                    text,
                    binding.span,
                    format!(
                        "'{operation_name}' has no parameter '{}'; it declares: {}",
                        binding.parameter.text,
                        if declared.is_empty() {
                            "none".to_string()
                        } else {
                            declared.join(", ")
                        }
                    ),
                )
                .with_suggestion(&binding.parameter.text, &declared),
            );
            continue;
        };
        let Some(source) = file_item(&binding.item.text) else {
            problems.push(
                unresolved(text, binding.span, case_file_items_help(&names))
                    .with_suggestion(&binding.item.text, &names),
            );
            continue;
        };
        // Walk the feature path through the item's class.
        let mut ty = source.ty.clone();
        let mut walked = true;
        for segment in &binding.path {
            match class_features(&ty, types)
                .into_iter()
                .find(|feature| feature.name == segment.text)
            {
                Some(feature) => ty = feature.type_,
                None => {
                    problems.push(
                        unresolved(
                            text.clone(),
                            binding.span,
                            format!("'{}' has no feature '{}'", type_label(&ty), segment.text),
                        )
                        .with_suggestion(
                            &segment.text,
                            class_features(&ty, types)
                                .iter()
                                .map(|feature| &feature.name),
                        ),
                    );
                    walked = false;
                    break;
                }
            }
        }
        if !walked {
            continue;
        }
        if !compatible(param, &ty) {
            let expected = match &param.type_ {
                phero_ir::ddd::DddTypeRef::Domain(expected) => type_label(expected),
                phero_ir::ddd::DddTypeRef::Dto { dto } => dto.clone(),
            };
            problems.push(unresolved(
                text,
                binding.span,
                format!(
                    "it supplies {}, but '{}' is {expected}",
                    type_label(&ty),
                    param.name
                ),
            ));
            continue;
        }
        bound.push(ParameterSource {
            parameter: param.name.clone(),
            item: source.name.clone(),
            path: (!binding.path.is_empty()).then(|| {
                binding
                    .path
                    .iter()
                    .map(|segment| segment.text.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            }),
        });
    }

    let mut parameters: Vec<ParameterSource> = Vec::new();
    let mut complete = true;
    for param in &operation.params {
        if let Some(explicit) = bound.iter().find(|source| source.parameter == param.name) {
            parameters.push(explicit.clone());
            continue;
        }
        if item
            .input_bindings
            .iter()
            .any(|binding| binding.parameter.text == param.name)
        {
            // An explicit entry that failed: already reported.
            complete = false;
            continue;
        }
        if let Some(named) = candidates
            .iter()
            .find(|candidate| candidate.name == param.name && compatible(param, &candidate.ty))
        {
            parameters.push(ParameterSource {
                parameter: param.name.clone(),
                item: named.name.clone(),
                path: None,
            });
            continue;
        }
        let features: Vec<&CaseFileItem> = candidates
            .iter()
            .copied()
            .filter(|candidate| {
                class_features(&candidate.ty, types)
                    .iter()
                    .any(|feature| feature.name == param.name && compatible(param, &feature.type_))
            })
            .collect();
        if let [only] = features.as_slice() {
            parameters.push(ParameterSource {
                parameter: param.name.clone(),
                item: only.name.clone(),
                path: Some(param.name.clone()),
            });
            continue;
        }
        complete = false;
        let help = if features.len() > 1 {
            format!(
                "several items have a '{}' feature ({}); bind it explicitly with `{} = \
                 <item>.{}`",
                param.name,
                features
                    .iter()
                    .map(|candidate| candidate.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                param.name,
                param.name
            )
        } else {
            format!(
                "list an item named '{}', or bind it with `{} = <item>` in the `inputs` list",
                param.name, param.name
            )
        };
        problems.push(
            Diagnostic::error(
                format!(
                    "{E_UNBOUND_SERVICE_PARAMETER} parameter '{}' of '{operation_name}' is not \
                     bound on service task '{}' in case '{case}'",
                    param.name, item.name
                ),
                Some(item.span),
            )
            .with_help(help),
        );
    }
    if checked {
        let failed = !problems.is_empty();
        local.extend(problems);
        if failed {
            return Vec::new();
        }
        parameters
    } else if complete {
        parameters
    } else {
        Vec::new()
    }
}

/// Validates a plan item's timer clauses (pherolang#464) and, for a
/// `timer`, returns its definition: `after`/`repeat` belong on a timer only
/// (`E0604`); the duration is ISO-8601 and the repeat count positive
/// (`E0632`); a timer carries no criteria or control flags (`E0633`).
fn timer_def(
    item: &dsl::CmmnItemDecl,
    case: &str,
    local: &mut Vec<Diagnostic>,
) -> Option<TimerDef> {
    if !matches!(item.kind, dsl::CmmnItemKind::Timer) {
        for span in [
            item.after.as_ref().map(|(_, span)| *span),
            item.repeat.as_ref().map(|(_, span)| *span),
        ]
        .into_iter()
        .flatten()
        {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_MISPLACED_CLAUSE} plan item '{}' in case '{case}' cannot declare a \
                         timer duration",
                        item.name
                    ),
                    Some(span),
                )
                .with_help("`after` and `repeat` belong in a `timer` plan item"),
            );
        }
        return None;
    }
    let invalid = |reason: String, span: Span| {
        Diagnostic::error(
            format!(
                "{E_INVALID_TIMER} invalid timer '{}' in case '{case}': {reason}",
                item.name
            ),
            Some(span),
        )
    };
    let duration = match &item.after {
        None => {
            local.push(
                invalid("no `after` duration".to_string(), item.span)
                    .with_help("declare when it fires, e.g. `after \"PT72H\";`"),
            );
            String::new()
        }
        Some((text, span)) => {
            if !is_iso8601_duration(text) {
                local.push(
                    invalid(format!("'{text}' is not an ISO-8601 duration"), *span).with_help(
                        "write `P[nY][nM][nW][nD][T[nH][nM][nS]]` with at least one component, \
                         e.g. `PT72H` or `P1DT12H`",
                    ),
                );
            }
            text.clone()
        }
    };
    let repeat = match &item.repeat {
        None => None,
        Some((count, span)) => match u32::try_from(*count) {
            Ok(count) if count > 0 => Some(count),
            _ => {
                local.push(invalid(
                    format!("repeat count {count} is not a positive count"),
                    *span,
                ));
                None
            }
        },
    };
    let forbidden = |what: &str, local: &mut Vec<Diagnostic>| {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_TIMER_FORBIDDEN_MEMBER} timer '{}' in case '{case}' cannot carry {what}",
                    item.name
                ),
                Some(item.span),
            )
            .with_help(
                "a timer is an event listener; give the work that waits on it `entry on \
                 <Timer>.occur;`",
            ),
        );
    };
    if !item.entry.is_empty() {
        forbidden("entry criteria", local);
    }
    if !item.exit.is_empty() {
        forbidden("exit criteria", local);
    }
    if item.required {
        forbidden("`required`", local);
    }
    if item.auto {
        forbidden("`auto`", local);
    }
    if item.repeats {
        forbidden("`repeats`", local);
    }
    Some(TimerDef { duration, repeat })
}

/// `true` when `text` is an ISO-8601 duration: `P`, then date components
/// (`Y`, `M`, `W`, `D`, in order) and an optional `T` with time components
/// (`H`, `M`, `S`, in order); at least one component overall and one after
/// a `T`. Each value is an unsigned integer with an optional `.`/`,`
/// fraction.
pub(crate) fn is_iso8601_duration(text: &str) -> bool {
    fn part(text: &str, units: &[char]) -> Option<usize> {
        let mut count = 0;
        let mut rest = text;
        let mut allowed = units;
        while !rest.is_empty() {
            let digits = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
                .unwrap_or(rest.len());
            let value = &rest[..digits];
            let valid_value = !value.is_empty()
                && value.chars().next().is_some_and(|c| c.is_ascii_digit())
                && value.chars().last().is_some_and(|c| c.is_ascii_digit())
                && value.chars().filter(|c| *c == '.' || *c == ',').count() <= 1;
            if !valid_value {
                return None;
            }
            let unit = rest[digits..].chars().next()?;
            let position = allowed.iter().position(|candidate| *candidate == unit)?;
            allowed = &allowed[position + 1..];
            rest = &rest[digits + unit.len_utf8()..];
            count += 1;
        }
        Some(count)
    }
    let Some(rest) = text.strip_prefix('P') else {
        return false;
    };
    let (date, time) = match rest.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (rest, None),
    };
    let Some(date_count) = part(date, &['Y', 'M', 'W', 'D']) else {
        return false;
    };
    match time {
        None => date_count > 0,
        Some(time) => part(time, &['H', 'M', 'S']).is_some_and(|count| count > 0),
    }
}

/// Type-checks one `when (...)` if-part against the synthetic case universe
/// (rule 10), returning the condition's verbatim interior text (wire rule
/// 9). Parse or type errors are diagnostics; the condition still lowers
/// with its text when only typing failed — the artifact is dropped on any
/// error anyway.
fn check_when(
    span: Span,
    source: &str,
    case: &str,
    item: &str,
    types: &phero_expr::DomainTypes,
    local: &mut Vec<Diagnostic>,
) -> Option<String> {
    // The span covers the raw parens; slice strictly inside (the
    // `when`-condition convention).
    let interior = when_interior(source, span).to_string();
    let checker = phero_expr::TypeChecker::new(types.clone()).with_self("", case);
    let when_help = format!("in the `when` of plan item '{item}' in case '{case}'");
    let wording = ConditionWording {
        parse_errors: ParseErrorPolicy::Emit,
        parse_prefix: format!("{E_INVALID_CRITERION_CONDITION} invalid criterion condition: "),
        type_errors_raw: true,
        boolean_prefix: format!("{E_NON_BOOLEAN_CRITERION_CONDITION} criterion condition "),
        lint: LintWording::Raw,
        parse_help: Some(when_help.clone()),
        typed_help: Some(when_help),
    };
    let outcome = check_condition(
        &interior,
        ConditionSpanning::Fixed(span),
        wording,
        Some(checker),
        None,
        local,
    );
    local.extend(outcome.lints);
    match outcome.triage {
        ConditionTriage::Unparsed => None,
        _ => Some(interior),
    }
}

/// Maps an AST multiplicity annotation onto the IR's bounds form. `None`
/// (no annotation) is `0..1` — the `.mox` feature convention.
fn ir_multiplicity(multiplicity: Option<&dsl::Multiplicity>) -> Multiplicity {
    let Some(multiplicity) = multiplicity else {
        return Multiplicity::OPTIONAL;
    };
    let (lower, upper) =
        engine_common::multiplicity_bounds(&multiplicity.kind, |_, value| value as u32);
    Multiplicity { lower, upper }
}

/// The resolved companion of a role's actor binding (CM1, pherolang#425):
/// the first actor block declaring the actor, across the provided models in
/// order. `None` when no provided model declares it (the unknown-actor
/// error has already fired, or no models were provided).
fn actor_ref(actor: &str, actors: &[(String, ActorModel)]) -> Option<phero_ir::cmmn::ActorRef> {
    actors
        .iter()
        .flat_map(|(_, model)| &model.blocks)
        .find(|block| block.actors.iter().any(|declared| declared.name == actor))
        .map(|block| phero_ir::cmmn::ActorRef::new(actor, block.name.clone()))
}

/// The design shaping a case-file item's class (CM1, pherolang#425): the
/// first non-DTO design across the supplied designs (for an owned case, the
/// owning application first) whose resolved class is the item's type.
fn case_design_ref(
    ty: &TypeRef,
    designs: &[(String, DddModel)],
) -> Option<phero_ir::cmmn::CaseDesignRef> {
    if !matches!(ty, TypeRef::Class { .. }) {
        return None;
    }
    designs.iter().find_map(|(_, model)| {
        model.modules.iter().find_map(|module| {
            module
                .designs
                .iter()
                .filter(|design| design.stereotype != phero_ir::ddd::Stereotype::Dto)
                .find(|design| design.type_ref.as_ref() == Some(ty))
                .map(|design| phero_ir::cmmn::CaseDesignRef {
                    module: module.name.clone(),
                    stereotype: design.stereotype,
                    aggregate_root: design.is_aggregate_root,
                    by_identity: design.stereotype == phero_ir::ddd::Stereotype::Entity
                        && design.is_aggregate_root == Some(true),
                })
        })
    })
}

/// The resolved companion of an `execute` binding (CM1, pherolang#425): the
/// service's declaration identity (`<Application>.<module>.<Service>`, the
/// [`phero_ir::ddd::TargetRef`] spelling) plus the operation. Called only
/// once the binding resolved to exactly one service carrying the operation.
fn operation_ref(design: &DddModel, service: &str, operation: &str) -> Option<OperationRef> {
    let module = design.modules.iter().find(|module| {
        module
            .services
            .iter()
            .any(|candidate| candidate.name == service)
    })?;
    let qualified = match &design.application {
        Some(application) => format!("{}.{}.{service}", application.name, module.name),
        None => format!("{}.{service}", module.name),
    };
    Some(OperationRef::new(qualified, module.name.clone(), operation))
}

/// Case authorization (CM3, issue pherolang#427): lowers every `requires:`
/// clause with its resolved companion and checks it against the provided
/// `.actor` models — the capability exists (`E0624`), a human task's
/// performer holds it (`E0625`), the clause sits on the case, a human task,
/// or a discretionary item (`E0627`) — and lints a service task whose
/// executed operation carries a capability no case role holds (`E0626`).
/// With no actor models the clauses lower unvalidated (the plain-compile
/// posture of every actor-dimension rule).
fn authorize_case(
    decl: &dsl::CmmnCase,
    case: &mut CaseDef,
    actors: &[(String, ActorModel)],
    designs_by_alias: &[(&str, &DddModel)],
    local: &mut Vec<Diagnostic>,
) {
    let declared = engine_common::declared_capabilities(actors.iter().map(|(_, model)| model));
    let check_known = |capability: &str, what: &str, span: Span, local: &mut Vec<Diagnostic>| {
        if actors.is_empty() || declared.contains(capability) {
            return;
        }
        let help = engine_common::declared_capabilities_help(&declared);
        local.push(
            Diagnostic::error(
                format!(
                    "{E_UNKNOWN_CASE_CAPABILITY} unknown capability '{capability}' required by \
                     {what} in case '{}'",
                    case.name
                ),
                Some(span),
            )
            .with_help(help)
            .with_suggestion(capability, &declared),
        );
    };

    if let Some((capability, span)) = &decl.requires {
        check_known(capability, "the case", *span, local);
        case.requires = Some(capability.clone());
        case.requires_ref = capability_ref(capability, actors);
    }

    let mut items: Vec<&dsl::CmmnItemDecl> = Vec::new();
    collect_item_decls(&decl.plan_items, &mut items);
    for item in items {
        let Some((capability, span)) = &item.requires else {
            continue;
        };
        let human = matches!(item.kind, dsl::CmmnItemKind::Task);
        if !human && !item.discretionary {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_MISPLACED_REQUIRES} plan item '{}' in case '{}' cannot require a \
                         capability",
                        item.name, case.name
                    ),
                    Some(*span),
                )
                .with_help(
                    "`requires:` belongs on the case, a human task, or a discretionary item; \
                     automated work carries the capabilities of what it executes",
                ),
            );
            continue;
        }
        check_known(capability, &format!("'{}'", item.name), *span, local);
        if let Some(lowered) = case
            .plan_items
            .iter_mut()
            .find(|candidate| candidate.name == item.name)
        {
            lowered.requires = Some(capability.clone());
            lowered.requires_ref = capability_ref(capability, actors);
        }
        // The performer's actor must hold the capability.
        if actors.is_empty() || !declared.contains(capability) {
            continue;
        }
        let Some((role_name, _)) = &item.performer else {
            continue;
        };
        let Some(actor) = case
            .roles
            .iter()
            .find(|role| &role.name == role_name)
            .and_then(|role| role.actor.as_deref())
        else {
            continue;
        };
        if !actor_may(actor, capability, actors) {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_PERFORMER_NOT_GRANTED} role '{role_name}' (actor '{actor}') performing \
                         '{}' in case '{}' is not granted capability '{capability}'",
                        item.name, case.name
                    ),
                    Some(*span),
                )
                .with_help(format!(
                    "grant `permit {capability}` to '{actor}' (or an actor it extends), or bind \
                     the role to an actor that holds it"
                )),
            );
        }
    }

    // The service lint: an executed operation's capabilities must be within
    // reach of some case role.
    if actors.is_empty() {
        return;
    }
    let role_actors: Vec<&str> = case
        .roles
        .iter()
        .filter_map(|role| role.actor.as_deref())
        .collect();
    let mut items: Vec<&dsl::CmmnItemDecl> = Vec::new();
    collect_item_decls(&decl.plan_items, &mut items);
    for item in items {
        let Some(clause) = &item.execute else {
            continue;
        };
        let Some((_, design)) = designs_by_alias
            .iter()
            .find(|(alias, _)| *alias == clause.alias)
        else {
            continue;
        };
        let Some(operation) = design
            .modules
            .iter()
            .flat_map(|module| &module.services)
            .filter(|service| service.name == clause.service)
            .flat_map(|service| &service.operations)
            .find(|operation| operation.name == clause.operation)
        else {
            continue;
        };
        for capability in &operation.capabilities {
            if !declared.contains(capability) {
                continue;
            }
            if role_actors
                .iter()
                .any(|actor| actor_may(actor, capability, actors))
            {
                continue;
            }
            local.push(
                Diagnostic::warning(
                    format!(
                        "{E_SERVICE_CAPABILITY_UNREACHABLE} service '{}' in case '{}' executes \
                         '{}.{}', which requires capability '{capability}' that no case role's \
                         actor holds",
                        item.name, case.name, clause.service, clause.operation
                    ),
                    Some(clause.span),
                )
                .with_help("bind a case role to an actor granted the capability"),
            );
        }
    }
}

/// Every plan-item declaration of a case, depth-first (stages first, then
/// their children) — the lowering order.
fn collect_item_decls<'a>(items: &'a [dsl::CmmnItemDecl], out: &mut Vec<&'a dsl::CmmnItemDecl>) {
    for item in items {
        out.push(item);
        if let dsl::CmmnItemKind::Stage { items } = &item.kind {
            collect_item_decls(items, out);
        }
    }
}

/// The resolved companion of a `requires:` capability (CM3): the first
/// actor block declaring it.
fn capability_ref(
    capability: &str,
    actors: &[(String, ActorModel)],
) -> Option<phero_ir::ddd::CapabilityRef> {
    actors
        .iter()
        .flat_map(|(_, model)| &model.blocks)
        .find(|block| {
            block
                .capabilities
                .iter()
                .any(|known| known.name == capability)
        })
        .map(|block| {
            phero_ir::ddd::CapabilityRef::new(capability).with_declared_in(Some(block.name.clone()))
        })
}

/// Whether `actor` may exercise `capability` under the provided policies
/// (CM3): a `permit` reaches the actor or an `extends` ancestor — through a
/// grant or a delegation **to** it — and no unconditional `forbid` blocks
/// it. A `when` guard is satisfiable (the analytics' may-analysis), so a
/// guarded permit counts and a guarded forbid does not block.
fn actor_may(actor: &str, capability: &str, actors: &[(String, ActorModel)]) -> bool {
    let blocks: Vec<&phero_ir::ActorsDef> =
        actors.iter().flat_map(|(_, model)| &model.blocks).collect();
    let mut lineage: Vec<&str> = Vec::new();
    let mut current = Some(actor);
    while let Some(name) = current {
        if lineage.contains(&name) {
            break;
        }
        lineage.push(name);
        current = blocks
            .iter()
            .flat_map(|block| &block.actors)
            .find(|candidate| candidate.name == name)
            .and_then(|candidate| candidate.extends.as_deref());
    }
    let entries = blocks.iter().flat_map(|block| {
        let grants = block
            .grants
            .iter()
            .filter(|grant| lineage.contains(&grant.actor.as_str()))
            .flat_map(|grant| &grant.entries);
        let delegated = block
            .delegations
            .iter()
            .filter(|delegation| lineage.contains(&delegation.to.as_str()))
            .flat_map(|delegation| &delegation.entries);
        grants.chain(delegated).collect::<Vec<_>>()
    });
    let mut permitted = false;
    for entry in entries {
        if entry.capability != capability {
            continue;
        }
        match entry.effect {
            phero_ir::GrantEffect::Permit => permitted = true,
            phero_ir::GrantEffect::Forbid if entry.when.is_none() => return false,
            phero_ir::GrantEffect::Forbid => {}
        }
    }
    permitted
}

/// The design of a class, across the supplied designs: the first non-DTO
/// design whose resolved class is `ty`, with its module.
fn designed<'a>(
    ty: &TypeRef,
    designs: &'a [(String, DddModel)],
) -> Option<(&'a phero_ir::ddd::Module, &'a phero_ir::ddd::Design)> {
    if !matches!(ty, TypeRef::Class { .. }) {
        return None;
    }
    designs.iter().find_map(|(_, model)| {
        model.modules.iter().find_map(|module| {
            module
                .designs
                .iter()
                .filter(|design| design.stereotype != phero_ir::ddd::Stereotype::Dto)
                .find(|design| design.type_ref.as_ref() == Some(ty))
                .map(|design| (module, design))
        })
    })
}

/// The lifecycle a case-file item's aggregate exposes to criteria (CM2,
/// pherolang#426): the design's machine transitions (by trigger) and the
/// domain events the operations **acting on that aggregate** emit (through
/// `emittedRefs`; pherolang#453 — never module-wide).
pub(crate) struct Lifecycle {
    item: String,
    machine: Option<phero_ir::ddd::StateMachine>,
    /// Each emitted event with every acting operation that emits it, in
    /// declaration order (`<Service>.<operation>`, or `<Design>.<operation>`
    /// for a child-scoped operation of the root).
    events: Vec<(phero_ir::ddd::EventRef, Vec<String>)>,
}

/// Whether a service operation acts on the aggregate `design` shapes
/// (pherolang#453): it delegates to — or binds as its body receiver — the
/// design's repository, its `transition` clause names the design's machine,
/// or it is a declared operation of a service whose only injected repository
/// is the design's.
fn acts_on(
    module: &phero_ir::ddd::Module,
    design: &phero_ir::ddd::Design,
    service: &phero_ir::ddd::Service,
    operation: &phero_ir::ddd::ServiceOperation,
) -> bool {
    let repository = design.repository.as_ref().map(|repo| repo.name.as_str());
    let own_repository = |name: &str, target: Option<&phero_ir::ddd::TargetRef>| {
        Some(name) == repository
            && target.is_none_or(|target| {
                target.kind == phero_ir::ddd::TargetKind::Repository && target.module == module.name
            })
    };
    if let Some(delegation) = &operation.delegation {
        if own_repository(&delegation.target, delegation.target_ref.as_ref()) {
            return true;
        }
    }
    if let Some(receiver) = &operation.body_receiver {
        if own_repository(receiver, None) {
            return true;
        }
    }
    if let (Some(transition), Some(machine)) = (&operation.transition, &design.machine) {
        let enum_name = match &machine.enum_type {
            TypeRef::Enum { name, .. } | TypeRef::Class { name, .. } => Some(name.as_str()),
            _ => None,
        };
        if transition.machine.is_some() && transition.machine.as_deref() == enum_name {
            return true;
        }
    }
    if operation.delegation.is_none() && operation.body_receiver.is_none() {
        // A declared operation names no receiver; it is attributed to an
        // aggregate only when its service injects exactly one repository
        // of this module, and that repository is the design's.
        let repositories: Vec<&str> = service
            .dependencies
            .iter()
            .zip(
                service
                    .dependency_refs
                    .iter()
                    .map(Some)
                    .chain(std::iter::repeat(None)),
            )
            .filter(|(name, target)| match target {
                Some(target) => {
                    target.kind == phero_ir::ddd::TargetKind::Repository
                        && target.module == module.name
                }
                None => module.designs.iter().any(|candidate| {
                    candidate
                        .repository
                        .as_ref()
                        .is_some_and(|repo| &repo.name == *name)
                }),
            })
            .map(|(name, _)| name.as_str())
            .collect();
        if let [only] = repositories.as_slice() {
            return Some(*only) == repository;
        }
    }
    false
}

impl Lifecycle {
    fn of(item: &str, ty: &TypeRef, designs: &[(String, DddModel)]) -> Self {
        let Some((module, design)) = designed(ty, designs) else {
            return Self {
                item: item.to_string(),
                machine: None,
                events: Vec::new(),
            };
        };
        let design_name = design
            .type_ref
            .as_ref()
            .and_then(|ty| match ty {
                TypeRef::Class { name, .. } => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let acting = module
            .services
            .iter()
            .flat_map(|service| {
                service
                    .operations
                    .iter()
                    .filter(|operation| acts_on(module, design, service, operation))
                    .map(|operation| (format!("{}.{}", service.name, operation.name), operation))
            })
            .chain(
                design
                    .child_operations
                    .iter()
                    .map(|operation| (format!("{design_name}.{}", operation.name), operation)),
            );
        let mut events: Vec<(phero_ir::ddd::EventRef, Vec<String>)> = Vec::new();
        for (qualified, operation) in acting {
            for reference in &operation.emitted_refs {
                match events
                    .iter_mut()
                    .find(|(seen, _)| seen.name == reference.name)
                {
                    Some((_, operations)) => {
                        if !operations.contains(&qualified) {
                            operations.push(qualified.clone());
                        }
                    }
                    None => events.push((reference.clone(), vec![qualified.clone()])),
                }
            }
        }
        Self {
            item: item.to_string(),
            machine: design.machine.clone(),
            events,
        }
    }

    /// The on-part `word` names on this item, when it is a machine trigger
    /// or an emitted domain event.
    fn on_part(&self, item: &str, word: &str) -> Option<OnPart> {
        if let Some(machine) = &self.machine {
            let transitions: Vec<&phero_ir::ddd::Transition> = machine
                .transitions
                .iter()
                .filter(|transition| transition.trigger.as_deref() == Some(word))
                .collect();
            if let Some(first) = transitions.first() {
                let mut from: Vec<String> = transitions
                    .iter()
                    .map(|transition| transition.from.clone())
                    .collect();
                from.sort();
                from.dedup();
                let to = &first.to;
                let sole_entry = transitions.iter().all(|transition| &transition.to == to)
                    && machine
                        .transitions
                        .iter()
                        .filter(|transition| &transition.to == to)
                        .all(|transition| {
                            transition.trigger.as_deref() == Some(word) && &transition.from != to
                        })
                    && &machine.initial != to;
                return Some(OnPart::Transition {
                    item: item.to_string(),
                    trigger: word.to_string(),
                    machine: machine.field.clone(),
                    from,
                    to: to.clone(),
                    sole_entry,
                });
            }
        }
        self.events
            .iter()
            .find(|(reference, _)| reference.name == word)
            .map(|(reference, operations)| OnPart::DomainEvent {
                item: item.to_string(),
                event: reference.clone(),
                operations: operations.clone(),
            })
    }

    /// Every lifecycle word this item reacts to beyond the standard
    /// case-file transitions.
    fn vocabulary(&self) -> Vec<String> {
        let mut words: Vec<String> = self
            .machine
            .iter()
            .flat_map(|machine| &machine.transitions)
            .filter_map(|transition| transition.trigger.clone())
            .collect();
        words.extend(
            self.events
                .iter()
                .map(|(reference, _)| reference.name.clone()),
        );
        words
    }
}

/// Resolves one `emits` name (CM4) to the imported `.evt` contract declaring
/// it: exactly one must (`E0630` otherwise; ambiguity reuses the on-part
/// code). The contract is the bucket key here; the caller rewrites it to the
/// import as written.
fn emitted_event(
    name: &dsl::Name,
    what: &str,
    case: &str,
    events: &[(String, EventModel)],
    local: &mut Vec<Diagnostic>,
) -> Option<phero_ir::ddd::EventRef> {
    let matches: Vec<&String> = events
        .iter()
        .filter(|(_, model)| model.events.iter().any(|event| event.name == name.text))
        .map(|(path, _)| path)
        .collect();
    match matches.as_slice() {
        [path] => Some(
            phero_ir::ddd::EventRef::new(name.text.clone()).with_contract(Some((*path).clone())),
        ),
        [] => {
            local.push(
                Diagnostic::error(
                    format!(
                        "{E_CASE_EMITS_UNKNOWN_EVENT} unknown event '{}' emitted by {what} in case \
                         '{case}'",
                        name.text
                    ),
                    Some(name.span),
                )
                .with_help(if events.is_empty() {
                    "no `.evt` models were provided"
                } else {
                    "emitted events must be declared in an imported `.evt` file"
                })
                .with_suggestion(&name.text, engine_common::event_names(events)),
            );
            None
        }
        _ => {
            local.push(Diagnostic::error(
                format!(
                    "{E_AMBIGUOUS_CASE_EVENT} ambiguous event '{}' in case '{case}'",
                    name.text
                ),
                Some(name.span),
            ));
            None
        }
    }
}

/// The case's subscriptions (CM4): one per `.evt` event its criteria watch
/// through a bare on-part, with the watching plan items, in first-mention
/// order.
fn case_subscriptions(
    plan_items: &[PlanItem],
    events: &[(String, EventModel)],
) -> Vec<phero_ir::cmmn::CaseSubscription> {
    let mut subscriptions: Vec<phero_ir::cmmn::CaseSubscription> = Vec::new();
    for item in plan_items {
        for criterion in item.entry.iter().chain(&item.exit) {
            for part in &criterion.on_parts {
                let OnPart::Event(name) = part else {
                    continue;
                };
                match subscriptions
                    .iter_mut()
                    .find(|subscription| &subscription.event.name == name)
                {
                    Some(subscription) => {
                        if !subscription.items.contains(&item.name) {
                            subscription.items.push(item.name.clone());
                        }
                    }
                    None => {
                        let contract = events
                            .iter()
                            .find(|(_, model)| model.events.iter().any(|event| &event.name == name))
                            .map(|(path, _)| path.clone());
                        subscriptions.push(phero_ir::cmmn::CaseSubscription {
                            event: phero_ir::ddd::EventRef::new(name.clone())
                                .with_contract(contract),
                            items: vec![item.name.clone()],
                        });
                    }
                }
            }
        }
    }
    subscriptions
}
