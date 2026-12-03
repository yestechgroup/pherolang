//! Type inlay hints (ST7, pherolang#493): the resolved type of each
//! subexpression of a `when` guard, an invariant, or a `.mox` `expr` body,
//! shown after it.
//!
//! **Off by default.** A client opts in with the initialization option
//! `{"inlayHints": true}`; only then does the server advertise the
//! capability. The types are the compiler's own — the driver records them
//! while it type-checks the document (`phero_driver::expression_types`), and
//! the `.mox` bodies are typed by the same checker the Rust backend lowers
//! them with — never a second inference.
//!
//! One hint per end position, and only the innermost expression ending
//! there, so `refundCents + cents` reads `refundCents: int + cents: int`.
//! Literals carry no hint.

use phero_driver::expression_types::{record_expression_types, ExpressionType};
use phero_driver::navigation::{FeatureSymbolKind, SymbolKind as NavKind};
use phero_driver::SurfaceKind;
use tower_lsp_server::ls_types::{InlayHint, InlayHintKind, InlayHintLabel, Position, Range, Uri};

use super::{DocumentSurface, PheroBackend};
use crate::position::PositionMap;

/// Whether the client opted in: `{"inlayHints": true}` or
/// `{"inlayHints": {"types": true}}` in the initialization options.
pub(super) fn opted_in(options: Option<&serde_json::Value>) -> bool {
    match options.and_then(|options| options.get("inlayHints")) {
        Some(serde_json::Value::Bool(enabled)) => *enabled,
        Some(serde_json::Value::Object(hints)) => {
            hints.get("types").and_then(serde_json::Value::as_bool) == Some(true)
        }
        _ => false,
    }
}

impl PheroBackend {
    /// The type hints of one open document within `range`; empty when the
    /// client did not opt in, the document is not open, or its surface
    /// types no expressions.
    pub(super) fn type_hints(&self, uri: &Uri, range: Range) -> Vec<InlayHint> {
        if !self.inlay_hints.get().copied().unwrap_or(false) {
            return Vec::new();
        }
        let Some((surface, text)) = self
            .documents
            .lock()
            .unwrap()
            .get(uri)
            .map(|document| (document.surface, document.text.clone()))
        else {
            return Vec::new();
        };
        let recorded = match surface {
            DocumentSurface::Known(SurfaceKind::Ddd) => {
                record_expression_types(|| self.compile_ddd_document(uri, &text)).1
            }
            DocumentSurface::Known(SurfaceKind::Actor) => {
                record_expression_types(|| self.compile_actor_document(uri, &text)).1
            }
            DocumentSurface::Known(SurfaceKind::Mox) => self.mox_types(uri, &text),
            _ => Vec::new(),
        };
        let map = self.positions(&text);
        hints(&text, &map, recorded, range)
    }

    /// A `.mox` document's types: its capability `when` conditions as the
    /// compile records them, and each `expr` body typed in the implicit
    /// `self` scope of its class with the operation's parameters bound.
    fn mox_types(&self, uri: &Uri, text: &str) -> Vec<ExpressionType> {
        let Some(path) = uri.to_file_path().map(|path| path.into_owned()) else {
            return Vec::new();
        };
        let key = path.display().to_string();
        let Ok(imports) =
            phero_driver::workspace_imports::collect_for_source_with(self.fs(), &key, &path, text)
        else {
            return Vec::new();
        };
        let (compilation, mut recorded) =
            record_expression_types(|| phero_driver::compile_str(&key, text, &imports));
        let Some(model) = compilation.model else {
            return recorded;
        };
        // Every `expr` body the navigation index locates: (class, feature,
        // body span).
        let bodies: Vec<(String, String, phero_driver::Span)> = self
            .with_navigation(uri, |_, index| {
                Some(
                    index
                        .definitions()
                        .filter_map(|(_, definition)| {
                            let span = definition.expr_body_span?;
                            let NavKind::Feature(
                                FeatureSymbolKind::Operation | FeatureSymbolKind::Derived,
                            ) = definition.kind
                            else {
                                return None;
                            };
                            let class = index.definition(definition.owner?).name.clone();
                            Some((class, definition.name.clone(), span))
                        })
                        .collect(),
                )
            })
            .unwrap_or_default();
        let types = phero_expr::TypeContext::from_model(&model);
        for (class, feature, span) in bodies {
            recorded.extend(body_types(&model, &types, text, &class, &feature, span));
        }
        recorded
    }
}

/// The typed subexpressions of one `expr` body, spanned in the document.
fn body_types(
    model: &phero_ir::Model,
    types: &phero_expr::TypeContext,
    text: &str,
    class: &str,
    feature: &str,
    span: phero_driver::Span,
) -> Vec<ExpressionType> {
    let Some((package, definition)) = model.packages.iter().find_map(|package| {
        package
            .classes
            .iter()
            .find(|candidate| {
                candidate.name == class
                    && (candidate.operations.iter().any(|op| op.name == feature)
                        || candidate.features.iter().any(|f| f.name == feature))
            })
            .map(|definition| (package.name.as_str(), definition))
    }) else {
        return Vec::new();
    };
    let mut checker = phero_expr::TypeChecker::new(types.clone()).with_self(package, class);
    if let Some(operation) = definition.operations.iter().find(|op| op.name == feature) {
        for param in &operation.params {
            checker =
                checker.with_binding(&param.name, phero_expr::Ty::from_type_ref(&param.type_));
        }
    }
    let Some(inner) = text.get(span.start + 1..span.end.saturating_sub(1)) else {
        return Vec::new();
    };
    let body = inner.trim();
    let base = span.start + 1 + (inner.len() - inner.trim_start().len());
    let Some(ast) = phero_expr::parse(body).ast else {
        return Vec::new();
    };
    checker
        .subexpression_types(&ast)
        .1
        .into_iter()
        .filter_map(|(sub, ty)| {
            Some(ExpressionType {
                text: body.get(sub.start..sub.end)?.to_string(),
                span: (base + sub.start..base + sub.end).into(),
                ty: ty.to_string(),
            })
        })
        .collect()
}

/// Whether `text` is a literal (no hint: its type is what it says).
fn is_literal(text: &str) -> bool {
    let first = text.chars().next();
    matches!(text, "true" | "false" | "null")
        || first.is_some_and(|c| c.is_ascii_digit() || c == '"')
        || text.starts_with("date(")
}

/// The hints for `recorded` in `range`: kept only where the document text
/// at the span is the recorded text, one per end position (the innermost),
/// literals dropped, in document order.
fn hints(
    text: &str,
    map: &PositionMap,
    recorded: Vec<ExpressionType>,
    range: Range,
) -> Vec<InlayHint> {
    let mut kept: Vec<ExpressionType> = recorded
        .into_iter()
        .filter(|typed| text.get(typed.span.start..typed.span.end) == Some(typed.text.as_str()))
        .collect();
    // Innermost per end: the shortest span ending there.
    kept.sort_by_key(|typed| (typed.span.end, std::cmp::Reverse(typed.span.start)));
    kept.dedup_by_key(|typed| typed.span.end);
    let in_range = |position: Position| {
        (position.line, position.character) >= (range.start.line, range.start.character)
            && (position.line, position.character) <= (range.end.line, range.end.character)
    };
    kept.into_iter()
        .filter(|typed| !is_literal(&typed.text))
        .map(|typed| (map.position_for(typed.span.end), typed.ty))
        .filter(|(position, _)| in_range(*position))
        .map(|(position, ty)| InlayHint {
            position,
            label: InlayHintLabel::String(format!(": {ty}")),
            kind: Some(InlayHintKind::TYPE),
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: None,
            data: None,
        })
        .collect()
}
