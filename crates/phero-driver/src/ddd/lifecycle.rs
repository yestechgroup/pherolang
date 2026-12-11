//! The persistence lifecycle of an entity design (pherolang#371): lowering
//! a `lifecycle { ... }` block to the effective
//! [`phero_ir::ddd::Lifecycle`] and checking it against the designed class.
//!
//! The block is the single source for how a stored record is deleted, so a
//! backend never has to infer it from DDL or flags. Every member value is a
//! closed vocabulary validated here (the parser keeps the authored word),
//! and the marker is resolved against the `.mox` class: the field must
//! exist, be single-valued, and fit the kind — `Timestamp` an optional
//! `date` or datatype feature, `Boolean` a `boolean` one, `Status` an enum
//! feature with a literal that enum declares.
//!
//! The lowered form is the **effective** lifecycle: soft deletion carries
//! its marker and its default visibility (`ExcludeByDefault` when
//! unwritten), hard deletion carries neither, and propagation is always
//! present (`Restrict` when unwritten). Codes `E0428`–`E0432`.

use std::collections::BTreeSet;

use phero_diagnostics::ddd::{
    E_LIFECYCLE_CONFLICT, E_LIFECYCLE_MARKER, E_LIFECYCLE_NOT_ENTITY, E_LIFECYCLE_SHAPE,
    E_LIFECYCLE_VALUE,
};
use phero_diagnostics::did_you_mean_adaptive;
use phero_ir::ddd::{
    DeletedVisibility, DeletionMarker, DeletionPropagation, DeletionStrategy, Lifecycle, MarkerKind,
};
use phero_ir::{PrimitiveType, TypeRef, Upper};
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;

use super::class_features;
use super::designs::stereotype_label;
use super::machines::enum_literals;

const DELETIONS: [(&str, DeletionStrategy); 2] = [
    ("Soft", DeletionStrategy::Soft),
    ("Hard", DeletionStrategy::Hard),
];
const MARKERS: [(&str, MarkerKind); 3] = [
    ("Timestamp", MarkerKind::Timestamp),
    ("Boolean", MarkerKind::Boolean),
    ("Status", MarkerKind::Status),
];
const VISIBILITIES: [(&str, DeletedVisibility); 3] = [
    ("ExcludeByDefault", DeletedVisibility::ExcludeByDefault),
    ("IncludeByDefault", DeletedVisibility::IncludeByDefault),
    ("ExplicitOnly", DeletedVisibility::ExplicitOnly),
];
const PROPAGATIONS: [(&str, DeletionPropagation); 4] = [
    ("Restrict", DeletionPropagation::Restrict),
    ("Cascade", DeletionPropagation::Cascade),
    ("SoftCascade", DeletionPropagation::SoftCascade),
    ("Ignore", DeletionPropagation::Ignore),
];

/// Looks a written word up in one closed vocabulary, reporting `E0429`
/// (with a did-you-mean) when it is not there.
fn closed<T: Copy>(
    table: &[(&str, T)],
    member: &str,
    word: &dsl::Name,
    class: &str,
    local: &mut Vec<Diagnostic>,
) -> Option<T> {
    if let Some((_, value)) = table.iter().find(|(name, _)| *name == word.text) {
        return Some(*value);
    }
    let names: BTreeSet<String> = table.iter().map(|(name, _)| name.to_string()).collect();
    let listed = table
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ");
    let help = match did_you_mean_adaptive(&word.text, &names) {
        Some(suggestion) => format!("did you mean `{suggestion}`? ({member} takes {listed})"),
        None => format!("{member} takes {listed}"),
    };
    local.push(
        Diagnostic::error(
            format!(
                "{E_LIFECYCLE_VALUE} unknown {member} '{}' in the lifecycle of '{class}'",
                word.text
            ),
            Some(word.span),
        )
        .with_help(help),
    );
    None
}

/// Lowers one design's `lifecycle` block, or `None` when it carries errors
/// (each reported once into `local`). `resolved` and `union` are the
/// designed class and the imported domain union; without them the marker's
/// field is not checked (and lowers without a resolved type).
pub(crate) fn lower_design_lifecycle(
    lifecycle: &dsl::DddLifecycle,
    design: &dsl::DddDesign,
    resolved: Option<&(String, String)>,
    union: Option<&phero_ir::Model>,
    local: &mut Vec<Diagnostic>,
) -> Option<Lifecycle> {
    let class = design.class.text.as_str();
    let before = local.len();
    if design.stereotype != dsl::DddStereotype::Entity {
        local.push(Diagnostic::error(
            format!(
                "{E_LIFECYCLE_NOT_ENTITY} lifecycle of '{class}' requires an entity design; \
                 '{class}' is designed as a {}",
                stereotype_label(design.stereotype)
            ),
            Some(lifecycle.span),
        ));
        return None;
    }

    // One pass over the members: duplicates, vocabularies.
    let mut seen: Vec<&'static str> = Vec::new();
    let mut deletion = None;
    let mut marker: Option<(MarkerKind, &dsl::Name, Option<&dsl::Name>, dsl::Span)> = None;
    let mut visibility = None;
    let mut propagation = None;
    for member in &lifecycle.members {
        let keyword = member.keyword();
        if seen.contains(&keyword) {
            local.push(Diagnostic::error(
                format!("{E_LIFECYCLE_SHAPE} duplicate '{keyword}' in the lifecycle of '{class}'"),
                Some(member.span()),
            ));
            continue;
        }
        seen.push(keyword);
        match member {
            dsl::DddLifecycleMember::Deletion { value, span } => {
                deletion = closed(&DELETIONS, keyword, value, class, local).map(|v| (v, *span));
            }
            dsl::DddLifecycleMember::Marker {
                kind,
                field,
                value,
                span,
            } => {
                if let Some(kind) = closed(&MARKERS, keyword, kind, class, local) {
                    marker = Some((kind, field, value.as_ref(), *span));
                }
            }
            dsl::DddLifecycleMember::Visibility { value, span } => {
                visibility =
                    closed(&VISIBILITIES, keyword, value, class, local).map(|v| (v, *span));
            }
            dsl::DddLifecycleMember::Propagation { value, span } => {
                propagation =
                    closed(&PROPAGATIONS, keyword, value, class, local).map(|v| (v, *span));
            }
        }
    }
    if !seen.contains(&"deletion") {
        local.push(
            Diagnostic::error(
                format!(
                    "{E_LIFECYCLE_SHAPE} the lifecycle of '{class}' declares no deletion strategy"
                ),
                Some(lifecycle.span),
            )
            .with_help("start the block with `deletion Soft;` or `deletion Hard;`"),
        );
    }
    if local.len() > before {
        return None;
    }
    let (deletion, deletion_span) = deletion?;

    // The members must agree with the strategy.
    match deletion {
        DeletionStrategy::Soft => {
            if marker.is_none() {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_LIFECYCLE_CONFLICT} the lifecycle of '{class}' soft-deletes \
                             but declares no marker"
                        ),
                        Some(deletion_span),
                    )
                    .with_help(
                        "add `marker Timestamp(<field>);`, `marker Boolean(<field>);`, or \
                         `marker Status(<field>, <Literal>);`",
                    ),
                );
            }
        }
        DeletionStrategy::Hard => {
            if let Some((_, _, _, span)) = marker {
                local.push(Diagnostic::error(
                    format!(
                        "{E_LIFECYCLE_CONFLICT} the lifecycle of '{class}' hard-deletes, so \
                         it takes no marker"
                    ),
                    Some(span),
                ));
            }
            if let Some((_, span)) = visibility {
                local.push(Diagnostic::error(
                    format!(
                        "{E_LIFECYCLE_CONFLICT} the lifecycle of '{class}' hard-deletes, so \
                         it takes no visibility"
                    ),
                    Some(span),
                ));
            }
            if let Some((DeletionPropagation::SoftCascade, span)) = propagation {
                local.push(Diagnostic::error(
                    format!(
                        "{E_LIFECYCLE_CONFLICT} the lifecycle of '{class}' hard-deletes, so \
                         `SoftCascade` cannot apply"
                    ),
                    Some(span),
                ));
            }
        }
    }

    // The marker resolves against the designed class.
    let marker = match marker {
        Some((kind, field, value, span)) => {
            check_marker(kind, field, value, span, class, resolved, union, local)
        }
        None => None,
    };
    if local.len() > before {
        return None;
    }

    Some(Lifecycle {
        deletion,
        marker,
        visibility: match deletion {
            DeletionStrategy::Soft => Some(
                visibility
                    .map(|(value, _)| value)
                    .unwrap_or(DeletedVisibility::ExcludeByDefault),
            ),
            DeletionStrategy::Hard => None,
        },
        propagation: propagation
            .map(|(value, _)| value)
            .unwrap_or(DeletionPropagation::Restrict),
    })
}

/// Checks a marker against the designed class and lowers it. Reports
/// `E0431` for an unknown feature, a multi-valued one, a type that does not
/// fit the kind, or a status literal mismatch.
#[allow(clippy::too_many_arguments)]
fn check_marker(
    kind: MarkerKind,
    field: &dsl::Name,
    value: Option<&dsl::Name>,
    span: dsl::Span,
    class: &str,
    resolved: Option<&(String, String)>,
    union: Option<&phero_ir::Model>,
    local: &mut Vec<Diagnostic>,
) -> Option<DeletionMarker> {
    let marker_error = |message: String, at: dsl::Span| {
        Diagnostic::error(
            format!(
                "{E_LIFECYCLE_MARKER} lifecycle marker '{}' of '{class}' {message}",
                field.text
            ),
            Some(at),
        )
    };
    // The status literal is the Status kind's alone.
    match (kind, value) {
        (MarkerKind::Status, None) => {
            local.push(
                marker_error("names no status literal".to_string(), span)
                    .with_help("write `marker Status(<field>, <Literal>);`"),
            );
            return None;
        }
        (MarkerKind::Timestamp | MarkerKind::Boolean, Some(extra)) => {
            local.push(marker_error(
                format!(
                    "takes no literal; '{}' applies to a Status marker only",
                    extra.text
                ),
                extra.span,
            ));
            return None;
        }
        _ => {}
    }

    let (Some((package, class_name)), Some(union)) = (resolved, union) else {
        // No domain: the marker lowers as written, unresolved.
        return Some(DeletionMarker {
            kind,
            field: field.text.clone(),
            value: value.map(|value| value.text.clone()),
            field_type: None,
        });
    };
    let features = class_features(union, package, class_name).unwrap_or_default();
    let Some(feature) = features.iter().find(|feature| feature.name == field.text) else {
        local.push(marker_error(
            "names no feature of the class".to_string(),
            field.span,
        ));
        return None;
    };
    if !matches!(feature.multiplicity.upper, Upper::Finite(1)) {
        local.push(marker_error(
            "is multi-valued; a marker is one value".to_string(),
            field.span,
        ));
        return None;
    }
    let fits = match kind {
        MarkerKind::Timestamp => {
            matches!(
                &feature.type_,
                TypeRef::Primitive(PrimitiveType::Date) | TypeRef::Datatype { .. }
            ) && feature.multiplicity.lower == 0
        }
        MarkerKind::Boolean => {
            matches!(&feature.type_, TypeRef::Primitive(PrimitiveType::Boolean))
        }
        MarkerKind::Status => matches!(&feature.type_, TypeRef::Enum { .. }),
    };
    if !fits {
        let expected = match kind {
            MarkerKind::Timestamp => "an optional (`[0..1]`) `date` or datatype feature",
            MarkerKind::Boolean => "a `boolean` feature",
            MarkerKind::Status => "an enum feature",
        };
        local.push(marker_error(
            format!("does not fit its kind: the marker needs {expected}"),
            field.span,
        ));
        return None;
    }
    if let (MarkerKind::Status, Some(value)) = (kind, value) {
        if let Some(literals) = enum_literals(Some(union), &feature.type_) {
            if !literals.contains(&value.text) {
                local.push(
                    marker_error(
                        format!("names '{}', which its enum does not declare", value.text),
                        value.span,
                    )
                    .with_help(format!("the enum declares: {}", literals.join(", "))),
                );
                return None;
            }
        }
    }
    Some(DeletionMarker {
        kind,
        field: field.text.clone(),
        value: value.map(|value| value.text.clone()),
        field_type: Some(feature.type_.clone()),
    })
}
