//! Data-backed delegations (pherolang#501): the `tenant` / `member of` /
//! `via` checks that need the complete class universe.
//!
//! A delegation with a `via <Grant> grantee <g> grantor <t> while (...)
//! scope <s>` clause carries its permits only while a record of `<Grant>`
//! binds the acting principal's `member of` instance (`g`) to the
//! resource's tenant (`t`). Lowering resolves the names it can see (the
//! grant class, the actor's membership, the block's tenant) and defers the
//! feature-level checks — which read the classes' features — to
//! [`check_pending_via`], run beside the `when` condition typing once every
//! class is lowered. [`fill_delegation_tenants`] then records each delegated
//! capability's tenant reference in the IR, so consumers (Cedar, SQL row
//! filters) never re-derive it.

use std::collections::BTreeSet;

use phero_expr::TypeContext;
use phero_ir as ir;
use phero_syntax::Span;

use crate::diagnostic::Diagnostic;

/// A resolved class: (package, name).
type ClassKey = (String, String);

/// One delegated capability: its name, its class (`None` when the class
/// failed to resolve), and the entry's capability-name span.
pub(crate) type DelegatedCapability = (String, Option<ClassKey>, Span);

/// One data-backed delegation awaiting its feature-level checks.
pub(crate) struct PendingVia {
    /// The delegation name (diagnostic wording).
    pub(crate) delegation: String,
    /// The resolved grant-record class (package, name).
    pub(crate) class: (String, String),
    /// Span of the written grant-record class.
    pub(crate) class_span: Span,
    /// The `grantee` feature name and its span.
    pub(crate) grantee: (String, Span),
    /// The delegation's `to` actor: its membership is looked up again over
    /// the whole union once every block is lowered.
    pub(crate) grantee_actor: String,
    /// The `to` actor's resolved `member of` class, when it has one (its
    /// absence is E0755, reported by the delegation passes).
    pub(crate) grantee_target: Option<(String, String)>,
    /// The `grantor` feature name and its span.
    pub(crate) grantor: (String, Span),
    /// The block's resolved `tenant` class, when declared (its absence is
    /// reported at lowering).
    pub(crate) tenant: Option<(String, String)>,
    /// The `scope` feature name and its span, when written.
    pub(crate) scope: Option<(String, Span)>,
    /// The delegated (`permit`) capabilities: name, resolved class, and the
    /// entry's capability-name span.
    pub(crate) capabilities: Vec<DelegatedCapability>,
}

/// Every feature of `package.name` and its class supertypes, subclass
/// first, cycle-safe. Empty when the class is not in the universe.
fn class_features(context: &TypeContext, package: &str, name: &str) -> Vec<ir::Feature> {
    let mut features = Vec::new();
    let mut queue = vec![(package.to_string(), name.to_string())];
    let mut visited = BTreeSet::new();
    while let Some(key) = queue.pop() {
        if !visited.insert(key.clone()) {
            continue;
        }
        let Some(info) = context.class(&key.0, &key.1) else {
            continue;
        };
        features.extend(info.features.iter().cloned());
        for extends in &info.extends {
            if let ir::TypeRef::Class { package, name } = extends {
                queue.push((package.clone(), name.clone()));
            }
        }
    }
    features
}

/// `true` for a stored, single-valued reference (`refers` or the
/// `container` back-pointer) to exactly `target`.
fn is_single_reference_to(feature: &ir::Feature, target: &(String, String)) -> bool {
    matches!(
        feature.kind,
        ir::FeatureKind::CrossReference | ir::FeatureKind::Container
    ) && !feature.is_derived
        && feature.multiplicity.upper == ir::Upper::Finite(1)
        && matches!(&feature.type_, ir::TypeRef::Class { package, name }
            if *package == target.0 && *name == target.1)
}

/// The tenant reference of a class: its single stored single-valued
/// reference to `tenant`. `Err(count)` when there is none (`0`) or the
/// reference is ambiguous (`> 1`).
pub(crate) fn tenant_feature(
    features: &[ir::Feature],
    tenant: &(String, String),
) -> Result<String, usize> {
    let matches: Vec<&ir::Feature> = features
        .iter()
        .filter(|feature| is_single_reference_to(feature, tenant))
        .collect();
    match matches.as_slice() {
        [only] => Ok(only.name.clone()),
        _ => Err(matches.len()),
    }
}

/// The help text suggesting a declared feature of the grant record.
fn feature_help(name: &str, features: &[ir::Feature]) -> Option<String> {
    let declared: BTreeSet<String> = features.iter().map(|f| f.name.clone()).collect();
    phero_diagnostics::did_you_mean_adaptive(name, &declared)
        .map(|suggestion| format!("did you mean `{suggestion}`?"))
}

/// Checks one reference clause (`grantee` / `grantor`): the feature exists
/// on the grant record and is a single-valued reference to `target`.
fn check_reference_clause(
    pending: &PendingVia,
    clause: &str,
    (feature, span): &(String, Span),
    target: Option<&(String, String)>,
    target_role: &str,
    features: &[ir::Feature],
    diags: &mut Vec<Diagnostic>,
) {
    let grant = &pending.class.1;
    let Some(found) = features.iter().find(|candidate| candidate.name == *feature) else {
        let mut diagnostic = Diagnostic::error(
            format!(
                "{} delegation '{}': grant record '{grant}' has no feature '{feature}' for `{clause}`",
                phero_diagnostics::E_VIA_REFERENCE,
                pending.delegation
            ),
            Some(*span),
        );
        if let Some(help) = feature_help(feature, features) {
            diagnostic = diagnostic.with_help(help);
        }
        diags.push(diagnostic);
        return;
    };
    let Some(target) = target else {
        return;
    };
    if !is_single_reference_to(found, target) {
        diags.push(
            Diagnostic::error(
                format!(
                    "{} delegation '{}': `{clause}` '{feature}' of '{grant}' must be a single-valued reference to '{}'",
                    phero_diagnostics::E_VIA_REFERENCE,
                    pending.delegation,
                    target.1
                ),
                Some(*span),
            )
            .with_help(format!(
                "declare `refers {} {feature}` on '{grant}' ({target_role})",
                target.1
            )),
        );
    }
}

/// The feature-level checks of one data-backed delegation (pherolang#501):
/// `grantee`/`grantor` are single-valued references to the `to` actor's
/// `member of` class and the block's `tenant` (E0757); `scope` is a
/// many-valued `String` or enum attribute (E0758) whose enum admits every
/// delegated capability (E0759); every delegated capability's class has
/// exactly one reference to the tenant (E0761); and the grant record does
/// not shadow `today` (E0762).
pub(crate) fn check_pending_via(pending: &PendingVia, context: &TypeContext) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let (package, grant) = &pending.class;
    let features = class_features(context, package, grant);
    if features.is_empty() && context.class(package, grant).is_none() {
        return diags;
    }
    if features.iter().any(|feature| feature.name == "today") {
        diags.push(
            Diagnostic::error(
                format!(
                    "{} delegation '{}': grant record '{grant}' declares a feature named 'today', which the `while` condition reserves for the host-supplied date",
                    phero_diagnostics::E_VIA_TODAY_SHADOWED,
                    pending.delegation
                ),
                Some(pending.class_span),
            )
            .with_help("rename the feature; `today` in a `while` condition is the current date"),
        );
    }
    check_reference_clause(
        pending,
        "grantee",
        &pending.grantee,
        pending.grantee_target.as_ref(),
        "the delegate's `member of` class",
        &features,
        &mut diags,
    );
    check_reference_clause(
        pending,
        "grantor",
        &pending.grantor,
        pending.tenant.as_ref(),
        "the block's `tenant`",
        &features,
        &mut diags,
    );
    if let Some((scope, span)) = &pending.scope {
        check_scope(pending, scope, *span, &features, context, &mut diags);
    }
    if let Some(tenant) = &pending.tenant {
        let mut seen = BTreeSet::new();
        for (capability, class, span) in &pending.capabilities {
            let Some((cap_package, cap_class)) = class else {
                continue;
            };
            if !seen.insert(capability.as_str()) {
                continue;
            }
            let cap_features = class_features(context, cap_package, cap_class);
            if let Err(count) = tenant_feature(&cap_features, tenant) {
                let problem = if count == 0 {
                    "has no single-valued reference to"
                } else {
                    "has more than one single-valued reference to"
                };
                diags.push(
                    Diagnostic::error(
                        format!(
                            "{} delegation '{}': capability '{capability}' is granted on '{cap_class}', which {problem} the tenant '{}'",
                            phero_diagnostics::E_VIA_NO_TENANT_REFERENCE,
                            pending.delegation,
                            tenant.1
                        ),
                        Some(*span),
                    )
                    .with_help(format!(
                        "a data-backed delegation matches the grant's grantor against the resource's tenant: give '{cap_class}' exactly one `refers {} <name>`",
                        tenant.1
                    )),
                );
            }
        }
    }
    diags
}

/// The `scope` clause: a stored many-valued `String` or enum attribute; an
/// enum must have a literal per delegated capability.
fn check_scope(
    pending: &PendingVia,
    scope: &str,
    span: Span,
    features: &[ir::Feature],
    context: &TypeContext,
    diags: &mut Vec<Diagnostic>,
) {
    let grant = &pending.class.1;
    let Some(found) = features.iter().find(|candidate| candidate.name == scope) else {
        let mut diagnostic = Diagnostic::error(
            format!(
                "{} delegation '{}': grant record '{grant}' has no feature '{scope}' for `scope`",
                phero_diagnostics::E_VIA_SCOPE,
                pending.delegation
            ),
            Some(span),
        );
        if let Some(help) = feature_help(scope, features) {
            diagnostic = diagnostic.with_help(help);
        }
        diags.push(diagnostic);
        return;
    };
    let many = found.multiplicity.upper != ir::Upper::Finite(1)
        && found.multiplicity.upper != ir::Upper::Finite(0);
    let element = match &found.type_ {
        ir::TypeRef::Primitive(ir::PrimitiveType::String) => Some(None),
        ir::TypeRef::Enum { package, name } => Some(Some((package.clone(), name.clone()))),
        _ => None,
    };
    let (true, false, ir::FeatureKind::Attribute, Some(element)) =
        (many, found.is_derived, found.kind, element)
    else {
        diags.push(
            Diagnostic::error(
                format!(
                    "{} delegation '{}': `scope` '{scope}' of '{grant}' must be a stored many-valued String or enum attribute",
                    phero_diagnostics::E_VIA_SCOPE,
                    pending.delegation
                ),
                Some(span),
            )
            .with_help(format!(
                "declare the admitted capability names as a set, e.g. `set String {scope}[0..*]`"
            )),
        );
        return;
    };
    let Some((enum_package, enum_name)) = element else {
        return;
    };
    let Some(members) = context.enum_members(&enum_package, &enum_name) else {
        return;
    };
    let mut seen = BTreeSet::new();
    for (capability, _, cap_span) in &pending.capabilities {
        if !seen.insert(capability.as_str()) || members.iter().any(|m| m == capability) {
            continue;
        }
        diags.push(
            Diagnostic::error(
                format!(
                    "{} delegation '{}': capability '{capability}' can never hold — `scope` '{scope}' is a set of '{enum_name}', which has no literal '{capability}'",
                    phero_diagnostics::E_VIA_SCOPE_UNADMITTED,
                    pending.delegation
                ),
                Some(*cap_span),
            )
            .with_help(format!(
                "add the literal `{capability}` to enum '{enum_name}', or drop the permit"
            )),
        );
    }
}

/// Records each data-backed delegation's tenant references in the IR
/// ([`ir::DelegationVia::tenants`]): one binding per distinct delegated
/// capability, in entry order. A capability whose reference cannot be
/// derived is skipped silently — [`check_pending_via`] reports it, and an
/// error discards the artifact.
pub(crate) fn fill_delegation_tenants(def: &mut ir::ActorsDef, context: &TypeContext) {
    let Some(ir::TypeRef::Class { package, name }) = def.tenant.clone() else {
        return;
    };
    let tenant = (package, name);
    let classes: Vec<(String, ir::TypeRef)> = def
        .capabilities
        .iter()
        .map(|capability| (capability.name.clone(), capability.class.clone()))
        .collect();
    for delegation in &mut def.delegations {
        let Some(via) = &mut delegation.via else {
            continue;
        };
        via.tenants.clear();
        let mut seen = BTreeSet::new();
        for entry in &delegation.entries {
            if entry.effect != ir::GrantEffect::Permit || !seen.insert(entry.capability.clone()) {
                continue;
            }
            let Some((_, ir::TypeRef::Class { package, name })) = classes
                .iter()
                .find(|(capability, _)| *capability == entry.capability)
            else {
                continue;
            };
            let features = class_features(context, package, name);
            if let Ok(feature) = tenant_feature(&features, &tenant) {
                via.tenants.push(ir::TenantBinding {
                    capability: entry.capability.clone(),
                    feature,
                });
            }
        }
    }
}
