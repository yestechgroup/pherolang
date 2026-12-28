//! The Rune statement IR ([`RuneBody`]) and its typechecker — RUNE-BODIES
//! stage 1 (`docs/RUNE-BODIES.md`).
//!
//! A Rune-lowered Rune function carries its behavior as *statements*:
//! named guards (`condition` / `post-condition`), `alias` bindings, and
//! `set`/`add` output-accumulation statements, optionally under a
//! `(attr: Enum->VALUE)` dispatch head. This module gives those statements a
//! neutral, versionless wire shape — every expression slot is an
//! **phero-expr program in source-text form** (parseable with
//! [`crate::parse`], the same front half every other surface uses) — and
//! types a whole body against a [`DomainTypes`] index: the function's inputs
//! are the named roots, `alias` names join the local scope in declaration
//! order, and `set`/`add` targets are checked against the output slot's
//! declared type by navigating the `->` path.
//!
//! phero-ir never depends on this module: the driver serializes a checked
//! body to one canonical JSON string (`serde_json::to_string` of these
//! derives, byte-pinned by the `tests/body.rs` shape tests) and stores it as
//! the operation's **`"rune"`** body target beside the verbatim
//! **`"rosetta"`** provenance text. A body that fails to translate or check
//! is *deferred*, not rejected: the driver attaches no `"rune"` target and
//! emits one warning (the documented generation-time deferral contract; the
//! backend keeps its stub).
//!
//! Scope visibility (the Rune AST's contract — non-post conditions cannot
//! see the output, post-conditions see everything):
//!
//! - **pre guards**: the inputs, plus the dispatch head's `VALUE` bound as
//!   an enum-typed name (the machine-state precedent: a value literal is a
//!   bare name). Guard expressions must be `boolean`.
//! - **binding *i***: the inputs and bindings `0..i` (declaration order).
//!   Any value type is accepted.
//! - **steps**: the inputs and every binding. A step's root is the output
//!   slot or a binding; `->` path segments navigate class features.
//!   `set` unifies exactly with the navigated slot; `add` requires a
//!   list-valued slot and appends its element type.
//! - **post guards**: inputs, bindings, and the output slot (reachable by
//!   its declared name), still `boolean`.
//!
//! # Trees or text
//!
//! The body shapes are generic over their slot type `E`. The wire form is
//! `RuneBody<String>` (the default), and [`check_body`] parses each slot
//! before typing it — the path for a decoded artifact (the Rust backend's
//! re-check). A host that **builds** the slots as trees uses
//! `RuneBody<Expr>`: [`check_typed_body`] types the trees directly, with no
//! parse, and [`RuneBody::to_source`] prints them through the canonical
//! printer ([`crate::print::print`]) for the wire. The sigil bridge is that host:
//! it lowers Rune expressions into phero-expr trees, never into text.

use std::borrow::Cow;

use phero_diagnostics::Rename;
use phero_ir::{Multiplicity, OperationParam, TypeRef};

use crate::ast::{Expr, Span};
use crate::checker::{feature_in_class, feature_result_ty, result_ty, DomainTypes, TypeChecker};
use crate::types::{NamedKind, Ty};
use serde::{Deserialize, Serialize};

/// One lowered Rune function body: guards, `alias` bindings, and
/// `set`/`add` steps, each in deterministic source order. Serialized as the
/// `"rune"` body target's canonical JSON (key order follows declaration
/// order; empty sections are omitted).
///
/// `E` is the slot type: source text on the wire (the default), or
/// [`Expr`] trees for a host that builds the slots directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuneBody<E = String> {
    /// `condition` / `post-condition` guards, conditions first (the
    /// dispatch head's synthetic pre guard leads), post-conditions last.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub guards: Vec<BodyGuard<E>>,
    /// `alias` bindings in declaration order.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<BodyBinding<E>>,
    /// `set`/`add` statements in declaration order.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<BodyStep<E>>,
}

impl<E> Default for RuneBody<E> {
    fn default() -> Self {
        RuneBody {
            guards: Vec::new(),
            bindings: Vec::new(),
            steps: Vec::new(),
        }
    }
}

impl<E> RuneBody<E> {
    /// Maps every slot through `f`, keeping the body's shape and order; the
    /// first error stops the map.
    ///
    /// # Errors
    ///
    /// The first error `f` returns.
    pub fn try_map<F, T, Err>(&self, mut f: F) -> Result<RuneBody<T>, Err>
    where
        F: FnMut(&E) -> Result<T, Err>,
    {
        Ok(RuneBody {
            guards: self
                .guards
                .iter()
                .map(|guard| {
                    Ok(BodyGuard {
                        expr: f(&guard.expr)?,
                        name: guard.name.clone(),
                        phase: guard.phase,
                    })
                })
                .collect::<Result<_, Err>>()?,
            bindings: self
                .bindings
                .iter()
                .map(|binding| {
                    Ok(BodyBinding {
                        expr: f(&binding.expr)?,
                        name: binding.name.clone(),
                    })
                })
                .collect::<Result<_, Err>>()?,
            steps: self
                .steps
                .iter()
                .map(|step| {
                    Ok(match step {
                        BodyStep::Set { root, path, expr } => BodyStep::Set {
                            root: root.clone(),
                            path: path.clone(),
                            expr: f(expr)?,
                        },
                        BodyStep::Add { root, path, expr } => BodyStep::Add {
                            root: root.clone(),
                            path: path.clone(),
                            expr: f(expr)?,
                        },
                    })
                })
                .collect::<Result<_, Err>>()?,
        })
    }
}

impl RuneBody<Expr> {
    /// The wire form: every slot tree printed through the canonical
    /// printer ([`crate::print::print`]), which reads back to the same tree.
    ///
    /// # Errors
    ///
    /// The printer's reason for the first slot with no faithful spelling.
    pub fn to_source(&self) -> Result<RuneBody, String> {
        self.try_map(crate::print::print)
    }
}

/// A named assertion: `phase` says whether it runs before (`Pre`) or after
/// (`Post`) the steps. `name` is the written `condition Name:` (absent for
/// unnamed guards). The expression must type `boolean` in the phase's scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyGuard<E = String> {
    /// The guard expression, phero-expr source text on the wire.
    pub expr: E,
    /// The written guard name, when the condition carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Before or after the steps.
    pub phase: GuardPhase,
}

/// The phase of a [`BodyGuard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuardPhase {
    /// A `condition`: asserted before the steps.
    Pre,
    /// A `post-condition`: asserted after the steps.
    Post,
}

/// An `alias name: expr` binding. The expression may be any value type; the
/// name joins the scope for everything declared after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyBinding<E = String> {
    /// The bound expression, phero-expr source text on the wire.
    pub expr: E,
    /// The bound name.
    pub name: String,
}

/// One `set`/`add` statement: an assignment to the output slot (or a
/// binding) after navigating an optional `->` feature path. `set` overwrites
/// with exactly the slot's type; `add` appends the element type of a
/// list-valued slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BodyStep<E = String> {
    /// `set root (-> feature)*: expr` — scalar overwrite of the slot.
    Set {
        /// The assign root: the output slot's name or a binding name.
        root: String,
        /// The `-> feature` chain, in written order; omitted when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        path: Vec<String>,
        /// The assigned expression, phero-expr source text on the wire.
        expr: E,
    },
    /// `add root (-> feature)*: expr` — append to a list-valued slot.
    Add {
        /// The assign root: the output slot's name or a binding name.
        root: String,
        /// The `-> feature` chain, in written order; omitted when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        path: Vec<String>,
        /// The appended element expression, phero-expr source text on the
        /// wire.
        expr: E,
    },
}

/// One failed body slot: where the body could not be checked and why. The
/// driver folds these into its single deferral warning naming the function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyError {
    /// The failing slot, e.g. ``guard 'PositiveNotional'``, ``binding
    /// 'base'``, ``set 'rate->price'``.
    pub slot: String,
    /// The parse or type error message(s) for the slot.
    pub message: String,
    /// The rename that would fix the slot's one error, when it is an
    /// unknown name close to a declared one.
    pub rename: Option<Rename>,
}

/// One failed slot inside the shared walk: the [`BodyError`] plus the span
/// its slot carries (`None` for a text slot, whose spans are relative to
/// the slot text and meaningless to the caller).
struct Failure {
    slot: String,
    message: String,
    span: Option<Span>,
}

/// The declared output slot of the function being checked: the lowered
/// return type with its multiplicity, under the name the Rune `output`
/// block wrote (post guards and steps reach it by that name).
#[derive(Debug, Clone, Copy)]
pub struct BodyOutput<'a> {
    /// The output slot's written name.
    pub name: &'a str,
    /// The lowered return type.
    pub type_: &'a TypeRef,
    /// The lowered return multiplicity (`None` is single-valued).
    pub multiplicity: Option<&'a Multiplicity>,
}

/// The dispatch head of the function being checked: `(attr: Enum->VALUE)`.
/// `attr` must name an input; `value` binds as an enum-typed name in the
/// pre-guard scope only.
#[derive(Debug, Clone, Copy)]
pub struct BodyDispatch<'a> {
    /// The dispatched input's name.
    pub input: &'a str,
    /// The input's enum type (the head's enumeration, as resolved onto the
    /// input).
    pub enum_type: &'a TypeRef,
    /// The pinned enum value as written.
    pub value: &'a str,
}

/// Types a lowered Rune body against `context`: `params` are the function's
/// inputs (lifted per the parameter rules), `output` the declared output
/// slot, `dispatch` the head when the function carries one. Every error is
/// reported per slot — the driver defers the whole body on the first one.
///
/// Each slot is source text, parsed before it is typed; a parse error is
/// that slot's error.
///
/// # Errors
///
/// Every failing slot, in the pinned order: guards, bindings, steps.
pub fn check_body(
    context: &DomainTypes,
    params: &[OperationParam],
    output: Option<BodyOutput<'_>>,
    dispatch: Option<BodyDispatch<'_>>,
    body: &RuneBody,
) -> Result<(), Vec<BodyError>> {
    check_slots(
        context,
        params,
        output,
        dispatch,
        body,
        |text: &String| {
            let parsed = crate::parse(text);
            if let Some(error) = parsed.errors.first() {
                return Err(error.message.clone());
            }
            parsed
                .ast
                .map(Cow::Owned)
                .ok_or_else(|| "the slot holds no expression".to_string())
        },
        |_| None,
    )
    .map_err(|failures| {
        failures
            .into_iter()
            .map(|failure| BodyError {
                slot: failure.slot,
                message: failure.message,
                rename: None,
            })
            .collect()
    })
}

/// Types a body whose slots are already [`Expr`] trees, with no parse:
/// the same rules, scopes, and error order as [`check_body`]. Every error
/// is paired with its slot tree's root span — in whatever source the host
/// spanned the tree with (the sigil bridge spans each tree with its Rune
/// statement).
///
/// # Errors
///
/// Every failing slot, in the pinned order: guards, bindings, steps.
pub fn check_typed_body(
    context: &DomainTypes,
    params: &[OperationParam],
    output: Option<BodyOutput<'_>>,
    dispatch: Option<BodyDispatch<'_>>,
    body: &RuneBody<Expr>,
) -> Result<(), Vec<(BodyError, Span)>> {
    check_slots(
        context,
        params,
        output,
        dispatch,
        body,
        |expr: &Expr| Ok(Cow::Borrowed(expr)),
        |expr: &Expr| Some(expr.span),
    )
    .map_err(|failures| {
        failures
            .into_iter()
            .map(|failure| {
                (
                    BodyError {
                        slot: failure.slot,
                        message: failure.message,
                        rename: None,
                    },
                    failure.span.unwrap_or_default(),
                )
            })
            .collect()
    })
}

/// The type a function input (or output slot) has in a body scope: the
/// declared type lifted by its multiplicity — `List` for to-many, `Option`
/// when the lower bound is 0, the plain type otherwise. Hosts that type
/// sub-expressions while they build a body (the sigil bridge's
/// cardinality-directed lowering) bind names with exactly this.
#[must_use]
pub fn slot_ty(type_: &TypeRef, multiplicity: Option<&Multiplicity>) -> Ty {
    result_ty(type_, multiplicity)
}

/// The shared body walk of [`check_body`] and [`check_typed_body`]:
/// `resolve` turns one slot into a tree (or a parse error message), and
/// `span_of` names the span a slot's errors carry.
fn check_slots<'b, E: 'b>(
    context: &DomainTypes,
    params: &[OperationParam],
    output: Option<BodyOutput<'_>>,
    dispatch: Option<BodyDispatch<'_>>,
    body: &'b RuneBody<E>,
    resolve: impl Fn(&'b E) -> Result<Cow<'b, Expr>, String>,
    span_of: impl Fn(&'b E) -> Option<Span>,
) -> Result<(), Vec<Failure>> {
    let type_in =
        |scope: &[(String, Ty)], slot_expr: &'b E, slot: &str, errors: &mut Vec<Failure>| {
            let span = span_of(slot_expr);
            match resolve(slot_expr) {
                Ok(tree) => type_tree(context, scope, &tree, span, slot, errors),
                Err(message) => {
                    errors.push(Failure {
                        slot: slot.to_string(),
                        message,
                        span,
                    });
                    None
                }
            }
        };
    // The named roots every scope starts from: the inputs, lifted per the
    // parameter rules (`List` for to-many, `Option` when the lower bound
    // is 0).
    let inputs: Vec<(String, Ty)> = params
        .iter()
        .map(|param| {
            (
                param.name.clone(),
                result_ty(&param.type_, param.multiplicity.as_ref()),
            )
        })
        .collect();
    // The output slot's type, lifted per the return rules.
    let output_ty = output.map(|output| {
        (
            output.name.to_string(),
            result_ty(output.type_, output.multiplicity),
        )
    });
    // The dispatch head's value: an enum-typed name in the pre-guard scope.
    let dispatch_literal =
        dispatch.map(|head| (head.value.to_string(), Ty::from_type_ref(head.enum_type)));

    // Bindings are checked first (post guards and steps see their types),
    // but the errors report in the pinned slot order: guards, bindings,
    // steps.
    let mut binding_errors = Vec::new();
    let mut bindings: Vec<(String, Option<Ty>)> = Vec::new();
    for binding in &body.bindings {
        let slot = format!("binding '{}'", binding.name);
        let scope = inputs
            .iter()
            .cloned()
            .chain(
                bindings
                    .iter()
                    .filter_map(|(name, ty)| ty.clone().map(|ty| (name.clone(), ty))),
            )
            .collect::<Vec<_>>();
        let ty = type_in(&scope, &binding.expr, &slot, &mut binding_errors);
        bindings.push((binding.name.clone(), ty));
    }

    // Guards: pre guards see the inputs (+ the dispatch literal), post
    // guards see inputs, bindings, and the output slot; both must be
    // boolean.
    let mut guard_errors = Vec::new();
    for guard in &body.guards {
        let slot = match &guard.name {
            Some(name) => format!("guard '{name}'"),
            None => match guard.phase {
                GuardPhase::Pre => "unnamed pre guard".to_string(),
                GuardPhase::Post => "unnamed post guard".to_string(),
            },
        };
        let mut scope = inputs.clone();
        match guard.phase {
            GuardPhase::Pre => {
                if let Some(literal) = &dispatch_literal {
                    scope.push(literal.clone());
                }
            }
            GuardPhase::Post => {
                scope.extend(
                    bindings
                        .iter()
                        .filter_map(|(name, ty)| ty.clone().map(|ty| (name.clone(), ty))),
                );
                if let Some((name, ty)) = &output_ty {
                    scope.push((name.clone(), ty.clone()));
                }
            }
        }
        match type_in(&scope, &guard.expr, &slot, &mut guard_errors) {
            Some(ty) if ty != Ty::boolean() => guard_errors.push(Failure {
                slot,
                message: format!("guard must be boolean, found {ty}"),
                span: span_of(&guard.expr),
            }),
            Some(_) => {}
            None => {}
        }
    }

    // Steps: the inputs and every (successfully checked) binding; the root
    // resolves to the output slot or a binding, then the path navigates
    // class features.
    let mut step_errors = Vec::new();
    let step_scope: Vec<(String, Ty)> = inputs
        .iter()
        .cloned()
        .chain(
            bindings
                .iter()
                .filter_map(|(name, ty)| ty.clone().map(|ty| (name.clone(), ty))),
        )
        .collect();
    for step in &body.steps {
        let (kind, root, path, expr) = match step {
            BodyStep::Set { root, path, expr } => ("set", root, path, expr),
            BodyStep::Add { root, path, expr } => ("add", root, path, expr),
        };
        let slot = if path.is_empty() {
            format!("{kind} '{root}'")
        } else {
            format!("{kind} '{root}->{}'", path.join("->"))
        };
        let span = span_of(expr);
        let slot_ty = match output_ty.as_ref().filter(|(name, _)| name == root) {
            Some((_, ty)) => Some(ty.clone()),
            None => match bindings.iter().rev().find(|(name, _)| name == root) {
                Some((_, Some(ty))) => Some(ty.clone()),
                Some((name, None)) => {
                    step_errors.push(Failure {
                        slot: slot.clone(),
                        message: format!(
                            "binding '{name}' failed to check, so the target slot's \
                                          type is unknown"
                        ),
                        span,
                    });
                    None
                }
                None => {
                    step_errors.push(Failure {
                        slot: slot.clone(),
                        message: format!(
                            "unknown step root '{root}': a step assigns the output slot or a \
                             binding"
                        ),
                        span,
                    });
                    None
                }
            },
        };
        let Some(base_ty) = slot_ty else {
            continue;
        };
        let slot_ty = navigate(context, base_ty, path, &slot, span, &mut step_errors);
        let Some(slot_ty) = slot_ty else {
            continue;
        };
        let Some(expr_ty) = type_in(&step_scope, expr, &slot, &mut step_errors) else {
            continue;
        };
        match step {
            BodyStep::Set { .. } => {
                if expr_ty != slot_ty {
                    step_errors.push(Failure {
                        slot,
                        message: format!("set types {expr_ty} but the target slot is {slot_ty}"),
                        span,
                    });
                }
            }
            BodyStep::Add { .. } => {
                let Some(element) = slot_ty.element() else {
                    step_errors.push(Failure {
                        slot,
                        message: format!("add requires a list-valued target slot, found {slot_ty}"),
                        span,
                    });
                    continue;
                };
                if expr_ty != *element {
                    step_errors.push(Failure {
                        slot,
                        message: format!(
                            "add appends {expr_ty} but the target slot carries {element}"
                        ),
                        span,
                    });
                }
            }
        }
    }

    if guard_errors.is_empty() && binding_errors.is_empty() && step_errors.is_empty() {
        Ok(())
    } else {
        Err(guard_errors
            .into_iter()
            .chain(binding_errors)
            .chain(step_errors)
            .collect())
    }
}

/// Types one slot tree under `scope`, recording every failure as a
/// [`BodyError`] on `slot` (spanned with `span`). Returns the tree's type
/// when it checked cleanly.
fn type_tree(
    context: &DomainTypes,
    scope: &[(String, Ty)],
    ast: &Expr,
    span: Option<Span>,
    slot: &str,
    errors: &mut Vec<Failure>,
) -> Option<Ty> {
    let mut checker = TypeChecker::new(context.clone());
    for (name, ty) in scope {
        checker = checker.with_binding(name.clone(), ty.clone());
    }
    match checker.type_of(ast) {
        Ok(ty) => Some(ty),
        Err(mut expr_errors) => {
            let message = if expr_errors.len() == 1 {
                expr_errors.pop().expect("one error").message
            } else {
                expr_errors
                    .into_iter()
                    .map(|error| error.message)
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            errors.push(Failure {
                slot: slot.to_string(),
                message,
                span,
            });
            None
        }
    }
}

/// Navigates a step's `->` path from `base`: every segment must name a
/// feature of a class-typed value (supertypes included). The final slot's
/// type keeps its `List`/`Option` lift — `add` needs the list, `set`
/// unifies against the lift.
fn navigate(
    context: &DomainTypes,
    base: Ty,
    path: &[String],
    slot: &str,
    span: Option<Span>,
    errors: &mut Vec<Failure>,
) -> Option<Ty> {
    let mut ty = base;
    for segment in path {
        let Ty::Named {
            kind: NamedKind::Class,
            package,
            name: class,
        } = &ty
        else {
            errors.push(Failure {
                slot: slot.to_string(),
                message: format!(
                    "cannot navigate '{segment}': the path so far types {ty}, not a class"
                ),
                span,
            });
            return None;
        };
        match feature_in_class(context, package, class, segment) {
            Some(feature) => ty = feature_result_ty(&feature),
            None => {
                errors.push(Failure {
                    slot: slot.to_string(),
                    message: format!("unknown feature '{segment}' on class '{class}'"),
                    span,
                });
                return None;
            }
        }
    }
    Some(ty)
}
