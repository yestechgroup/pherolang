//! The function body targets (the module contract's rule 8): the verbatim
//! `"rosetta"` text and the checked `"rune"` statement body.
//!
//! # Trees, not text
//!
//! Every statement expression lowers **directly** from the resolved Rune
//! [`RuneExpr`] tree into a phero-expr [`Expr`] tree; nothing is printed and
//! re-parsed on the way to the typechecker. The body is typed as trees
//! ([`phero_expr::body::check_typed_body`]), and only the checked trees are
//! printed, once, for the wire (the `"rune"` slots are phero-expr source
//! text, [`phero_expr::print()`]: faithful, so the Rust backend's re-parse
//! reads back exactly the trees that were checked).
//!
//! The Rune tree carries no spans, so every node of a slot tree carries its
//! **statement's** span (the `condition`, `alias`, or `set`/`add`
//! declaration; the head's attribute for a dispatch guard): a deferral
//! warning points at the statement that failed, in the Rune source.
//!
//! Constructs with no phero-expr form are named, never "unsupported"
//! ([`fragment`]); their statement defers the body (the deferral contract).

use phero_diagnostics::domain::E_RUNE_FUNCTION_PARTIAL;
use phero_expr::body::{
    BodyBinding, BodyDispatch, BodyGuard, BodyOutput, BodyStep, GuardPhase, RuneBody,
};
use phero_expr::{AlgebraKind, BinOp, DomainTypes, Expr, ExprKind, Spanned, Ty, TypeChecker, UnOp};
use phero_ir as ir;
use phero_rune_model::expr::Expr as RuneExpr;
use phero_rune_model::ModelFile;
use phero_syntax::Span;

use super::lowering::{BuiltinDef, Lowerer};
use super::BUILTIN_NAMESPACE;
use crate::diagnostic::Diagnostic;

impl Lowerer<'_> {
    /// Attaches the declaration's verbatim Rune source — sliced out of the
    /// file's retained text by its span — as the `"rosetta"` body target,
    /// ends-trimmed (contract rule 8): Rune element spans consume trailing
    /// whitespace, so the raw slice typically ends with the declaration's
    /// trailing blank line and the artifact does not carry it. Interior
    /// indentation and whitespace are never reformatted, and the IR never
    /// parses the text (wire contract rule 15).
    pub(super) fn with_rosetta_body(
        &self,
        file: &ModelFile,
        span: phero_rune_model::Span,
        operation: &mut ir::Operation,
    ) {
        if let Some(text) = self.texts.get(file.name.as_str()) {
            operation.bodies.insert(
                "rosetta".to_string(),
                text[span.start..span.end].trim_end().to_string(),
            );
        }
    }

    /// Lowers a statement-bearing function's statements into the checked
    /// **`"rune"`** body target (rule 8's statement contract, RUNE-BODIES
    /// stage 1): the dispatch head becomes the leading synthetic pre guard
    /// `attr == VALUE`, `condition`s become pre guards (in written order),
    /// `post-condition`s become post guards, `alias`es become bindings, and
    /// `set`/`add` statements become steps — all in deterministic source
    /// order. A function with a dispatch head **or** any non-empty
    /// statement collection qualifies; a `LibraryFunction` carries no
    /// statements in the Rune AST, so `"rune"` never appears for one.
    ///
    /// Deferral contract: when a statement fragment has no phero-expr form or
    /// the body fails its typecheck, NO `"rune"` body is attached and ONE
    /// warning names the function and the failing slot, spanned at the
    /// failing statement. The verbatim `"rosetta"` text and the operation
    /// itself are untouched — the backend keeps its stub for the function.
    pub(super) fn with_rune_body(
        &mut self,
        file: &ModelFile,
        function: &phero_rune_model::Function,
        operation: &mut ir::Operation,
        output: &phero_rune_model::Attribute,
    ) {
        let statement_bearing = function.dispatch.is_some()
            || !function.shortcuts.is_empty()
            || !function.conditions.is_empty()
            || !function.operations.is_empty()
            || !function.post_conditions.is_empty();
        if !statement_bearing {
            return;
        }
        match self.lower_rune_body(function, operation, output) {
            Ok(body) => {
                operation.bodies.insert(
                    "rune".to_string(),
                    serde_json::to_string(&body).expect("the rune body serializes"),
                );
            }
            Err(Deferral { reason, span }) => {
                self.warnings.push((
                    file.name.clone(),
                    Diagnostic::warning(
                        format!(
                            "function '{}' lowers without a \"rune\" body: {reason}",
                            function.name
                        ),
                        Some(span),
                    )
                    .numbered(E_RUNE_FUNCTION_PARTIAL)
                    .with_help(
                        "the statement stays in the verbatim \"rosetta\" body; the backend \
                         keeps its stub (docs/RUNE-BODIES.md deferral contract)",
                    ),
                ));
            }
        }
    }

    /// Builds the wire [`RuneBody`] for one function: the AST statement
    /// collections in source order, every expression lowered to a phero-expr
    /// tree, the whole body type-checked as trees against the lowered
    /// namespace context ([`phero_expr::body::check_typed_body`]), then
    /// printed. The first failure — lowering or typing — defers with a
    /// slot-tagged reason spanned at its statement.
    fn lower_rune_body(
        &self,
        function: &phero_rune_model::Function,
        operation: &ir::Operation,
        output: &phero_rune_model::Attribute,
    ) -> Result<RuneBody, Deferral> {
        let mut body: RuneBody<Expr> = RuneBody::default();
        let function_span = to_span(function.span);

        // The dispatch head leads: the synthetic pre guard pinning the
        // branch (`attr == VALUE`), named after the head's value.
        let mut dispatch_enum = None;
        if let Some(head) = &function.dispatch {
            let span = to_span(head.attribute_span);
            let attribute = operation
                .params
                .iter()
                .find(|param| param.name == head.attribute)
                .ok_or_else(|| Deferral {
                    reason: format!(
                        "dispatch head '{}' is not an input of the function",
                        head.attribute
                    ),
                    span,
                })?;
            match &attribute.type_ {
                ir::TypeRef::Enum { .. } => {
                    dispatch_enum = Some(attribute.type_.clone());
                    let guard = node(
                        ExprKind::Binary {
                            op: BinOp::Eq,
                            lhs: Box::new(node(ExprKind::Name(head.attribute.clone()), span)),
                            rhs: Box::new(node(ExprKind::Name(head.value.clone()), span)),
                        },
                        span,
                    );
                    let slot = format!("dispatch head '{}'", head.attribute);
                    body.guards.push(BodyGuard {
                        expr: spellable(guard, &slot, span)?,
                        name: Some(head.value.clone()),
                        phase: GuardPhase::Pre,
                    });
                }
                _ => {
                    return Err(Deferral {
                        reason: format!(
                            "dispatch head '{}' does not lower to an enum",
                            head.attribute
                        ),
                        span,
                    });
                }
            }
        }

        // The scopes the slots lower in (the checker's scope rules): the
        // inputs everywhere, the dispatch value in pre guards, the bindings
        // after their declaration, and the output slot in post guards. The
        // lowering types sub-expressions in them where a Rune construct's
        // phero-expr form depends on its operand's cardinality (`exists`,
        // `is absent`) and to bind closure parameters.
        let context = self.body_context();
        let lowering = Lowering { context: &context };
        let inputs: Scope = operation
            .params
            .iter()
            .map(|param| {
                (
                    param.name.clone(),
                    phero_expr::body::slot_ty(&param.type_, param.multiplicity.as_ref()),
                )
            })
            .collect();
        let mut pre_scope = inputs.clone();
        if let (Some(head), Some(enum_type)) = (&function.dispatch, dispatch_enum.as_ref()) {
            pre_scope.push((head.value.clone(), Ty::from_type_ref(enum_type)));
        }

        // Conditions → pre guards, in written order. (Sigil types may carry
        // unnamed conditions; a function condition keeps whatever name it
        // has.)
        let guard_slot = |condition: &phero_rune_model::Condition| match &condition.name {
            Some(name) => format!("guard '{name}'"),
            None => "unnamed guard".to_string(),
        };
        for condition in &function.conditions {
            body.guards.push(BodyGuard {
                expr: lowering.slot(
                    &condition.expression,
                    &guard_slot(condition),
                    to_span(condition.span),
                    &pre_scope,
                )?,
                name: condition.name.clone(),
                phase: GuardPhase::Pre,
            });
        }

        // Aliases → bindings, in declaration order: binding *i* sees the
        // inputs and bindings `0..i`. They lower before the post guards
        // (which see them), but a failure still reports in the slot order:
        // guards, then bindings, then steps.
        let mut binding_scope = inputs.clone();
        let mut bindings: Vec<Result<BodyBinding<Expr>, Deferral>> = Vec::new();
        for shortcut in &function.shortcuts {
            let slot = format!("binding '{}'", shortcut.name);
            let lowered = lowering.slot(
                &shortcut.expression,
                &slot,
                to_span(shortcut.span),
                &binding_scope,
            );
            if let Ok(tree) = &lowered {
                if let Some(ty) = lowering.type_of(tree, &binding_scope) {
                    binding_scope.push((shortcut.name.clone(), ty));
                }
            }
            bindings.push(lowered.map(|expr| BodyBinding {
                name: shortcut.name.clone(),
                expr,
            }));
        }

        // Post-conditions → post guards, in written order: they see the
        // inputs, the bindings, and the output slot by its written name.
        let mut post_scope = binding_scope.clone();
        post_scope.push((
            output.name.clone(),
            phero_expr::body::slot_ty(
                &operation.return_type,
                operation.return_multiplicity.as_ref(),
            ),
        ));
        for condition in &function.post_conditions {
            body.guards.push(BodyGuard {
                expr: lowering.slot(
                    &condition.expression,
                    &guard_slot(condition),
                    to_span(condition.span),
                    &post_scope,
                )?,
                name: condition.name.clone(),
                phase: GuardPhase::Post,
            });
        }
        for binding in bindings {
            body.bindings.push(binding?);
        }

        // set/add statements → steps, in declaration order; the slot label
        // mirrors the checker's (the root and its `->` path). Steps see the
        // inputs and every binding.
        for statement in &function.operations {
            let kind = if statement.add { "add" } else { "set" };
            let path: Vec<String> = statement
                .path
                .iter()
                .map(|segment| segment.feature.clone())
                .collect();
            let slot = if path.is_empty() {
                format!("{kind} '{}'", statement.assign_root)
            } else {
                format!("{kind} '{}->{}'", statement.assign_root, path.join("->"))
            };
            let expr = lowering.slot(
                &statement.expression,
                &slot,
                to_span(statement.span),
                &binding_scope,
            )?;
            let root = statement.assign_root.clone();
            body.steps.push(if statement.add {
                BodyStep::Add { root, path, expr }
            } else {
                BodyStep::Set { root, path, expr }
            });
        }

        // Typecheck the whole body, as trees, against the lowered namespace
        // context: the inputs are the named roots, the output slot is
        // reachable by its written name (post guards and steps), and the
        // dispatch value binds in the pre-guard scope.
        let output_ref = BodyOutput {
            name: &output.name,
            type_: &operation.return_type,
            multiplicity: operation.return_multiplicity.as_ref(),
        };
        let dispatch = match (&function.dispatch, dispatch_enum.as_ref()) {
            (Some(head), Some(enum_type)) => Some(BodyDispatch {
                input: &head.attribute,
                enum_type,
                value: &head.value,
            }),
            _ => None,
        };
        phero_expr::body::check_typed_body(
            &context,
            &operation.params,
            Some(output_ref),
            dispatch,
            &body,
        )
        .map_err(|errors| {
            let (first, span) = &errors[0];
            Deferral {
                reason: format!("{}: {}", first.slot, first.message),
                span: if *span == Span::default() {
                    function_span
                } else {
                    *span
                },
            }
        })?;
        // Every slot was proven spellable while it lowered.
        Ok(body
            .to_source()
            .expect("every slot tree was checked spellable"))
    }

    /// The type universe a lowered body is checked against: every lowered
    /// user namespace (classes with their features, enums, datatypes,
    /// interfaces) plus the builtin definitions lowered content referenced.
    /// Assembled incrementally — never a synthesized `phero_ir::Model`.
    fn body_context(&self) -> phero_expr::DomainTypes {
        let mut context = phero_expr::DomainTypes::default();
        for namespace in &self.order {
            let Some(content) = self.packages.get(namespace) else {
                continue;
            };
            for class in &content.classes {
                context.insert_class(
                    namespace,
                    &class.name,
                    class.extends.clone(),
                    class.features.clone(),
                    class.operations.clone(),
                );
            }
            for enum_ in &content.enums {
                context.insert_enum(
                    namespace,
                    &enum_.name,
                    enum_
                        .literals
                        .iter()
                        .map(|literal| literal.name.clone())
                        .collect(),
                );
            }
            for datatype in &content.datatypes {
                context.insert_named(namespace, &datatype.name, phero_expr::NamedKind::Datatype);
            }
            for interface in &content.interfaces {
                context.insert_named(namespace, &interface.name, phero_expr::NamedKind::Interface);
            }
        }
        for (name, definition) in &self.builtins {
            match definition {
                BuiltinDef::Datatype(_) => {
                    context.insert_named(BUILTIN_NAMESPACE, name, phero_expr::NamedKind::Datatype);
                }
                BuiltinDef::Enum(enum_def) => {
                    context.insert_enum(
                        BUILTIN_NAMESPACE,
                        name,
                        enum_def
                            .literals
                            .iter()
                            .map(|literal| literal.name.clone())
                            .collect(),
                    );
                }
            }
        }
        context
    }
}

/// One deferred body: the slot-tagged reason and the statement it points at.
struct Deferral {
    reason: String,
    span: Span,
}

/// A Rune model span as a driver span.
fn to_span(span: phero_rune_model::Span) -> Span {
    Span::from(span.start..span.end)
}

/// A phero-expr node spanned with its statement.
fn node(kind: ExprKind, span: Span) -> Expr {
    Expr::new(kind, span)
}

/// A lowering scope: the names a slot sees, with their phero-expr types.
type Scope = Vec<(String, Ty)>;

/// The implicit closure parameter: Rune's `item`, a reserved word, so it can
/// never collide with a written name.
const IMPLICIT_PARAMETER: &str = "item";

/// Lowers Rune statement expressions into phero-expr trees against the
/// body's type universe.
struct Lowering<'a> {
    context: &'a DomainTypes,
}

impl Lowering<'_> {
    /// Lowers one statement expression in `scope`, tagging any failure with
    /// its slot and spanning it at the statement.
    fn slot(
        &self,
        expr: &RuneExpr,
        slot: &str,
        span: Span,
        scope: &Scope,
    ) -> Result<Expr, Deferral> {
        let tree = self.lower(expr, span, scope).map_err(|reason| Deferral {
            reason: format!("{slot}: {reason}"),
            span,
        })?;
        spellable(tree, slot, span)
    }

    /// The type of an already-lowered tree in `scope`, or `None` when it
    /// does not type (the body check reports why).
    fn type_of(&self, tree: &Expr, scope: &Scope) -> Option<Ty> {
        let mut checker = TypeChecker::new(self.context.clone());
        for (name, ty) in scope {
            checker = checker.with_binding(name.clone(), ty.clone());
        }
        checker.type_of(tree).ok()
    }

    /// Lowers a resolved Rune expression into a phero-expr tree: `->`
    /// navigation is feature access, `=`/`<>` are `==`/`!=`, `and`/`or` are
    /// `&&`/`||`, `if … then … else …` is the braced `if`, `default` is
    /// `?:`, a list literal is a list literal, an inline function (explicit
    /// single-parameter, or implicit over `item`) is a lambda,
    /// `count`/`sum`/`first`/`filter`/`extract` are the collection algebra,
    /// and `exists`/`is absent` follow their operand's cardinality
    /// ([`Lowering::presence`]). Constructs with no phero-expr form return
    /// their named reason ([`fragment`]).
    #[allow(clippy::too_many_lines)]
    fn lower(&self, expr: &RuneExpr, span: Span, scope: &Scope) -> Result<Expr, String> {
        use phero_rune_model::expr::{
            ArithmeticOperator, CardinalityModifier, ComparisonOperator, EqualityOperator,
            LogicalOperator,
        };
        let boxed = |inner: &RuneExpr| self.lower(inner, span, scope).map(Box::new);
        let kind = match expr {
            RuneExpr::BooleanLiteral { value } => ExprKind::Bool(*value),
            RuneExpr::StringLiteral { value } => ExprKind::String(value.clone()),
            RuneExpr::IntLiteral { text } => return int_literal(text, span),
            RuneExpr::NumberLiteral { text } => return number_literal(text, span),
            RuneExpr::ListLiteral { elements } => ExprKind::ListLiteral(
                elements
                    .iter()
                    .map(|element| self.lower(element, span, scope))
                    .collect::<Result<_, _>>()?,
            ),
            RuneExpr::ImplicitVariable => ExprKind::Name(IMPLICIT_PARAMETER.to_string()),
            RuneExpr::SymbolReference {
                symbol,
                explicit_arguments: false,
                ..
            } => ExprKind::Name(symbol.clone()),
            RuneExpr::SymbolReference {
                symbol,
                explicit_arguments: true,
                raw_args,
            } => ExprKind::FunctionCall {
                name: spanned(symbol, span),
                args: raw_args
                    .iter()
                    .map(|arg| self.lower(arg, span, scope))
                    .collect::<Result<_, _>>()?,
            },
            RuneExpr::FeatureCall {
                receiver,
                feature: Some(feature),
            } => ExprKind::FeatureAccess {
                receiver: boxed(receiver)?,
                name: spanned(feature, span),
                optional_safe: false,
            },
            RuneExpr::ArithmeticOperation {
                operator,
                left,
                right,
            } => ExprKind::Binary {
                op: match operator {
                    ArithmeticOperator::Add => BinOp::Add,
                    ArithmeticOperator::Subtract => BinOp::Sub,
                    ArithmeticOperator::Multiply => BinOp::Mul,
                    ArithmeticOperator::Divide => BinOp::Div,
                },
                lhs: boxed(left)?,
                rhs: boxed(right)?,
            },
            RuneExpr::LogicalOperation {
                operator,
                left,
                right,
            } => ExprKind::Binary {
                op: match operator {
                    LogicalOperator::And => BinOp::And,
                    LogicalOperator::Or => BinOp::Or,
                },
                lhs: boxed(left)?,
                rhs: boxed(right)?,
            },
            RuneExpr::EqualityOperation {
                operator,
                card_mod: CardinalityModifier::None,
                left,
                right,
            } => ExprKind::Binary {
                op: match operator {
                    EqualityOperator::Eq => BinOp::Eq,
                    EqualityOperator::NotEq => BinOp::Ne,
                },
                lhs: boxed(left)?,
                rhs: boxed(right)?,
            },
            RuneExpr::ComparisonOperation {
                operator,
                card_mod: CardinalityModifier::None,
                left,
                right,
            } => ExprKind::Binary {
                op: match operator {
                    ComparisonOperator::Ge => BinOp::Ge,
                    ComparisonOperator::Le => BinOp::Le,
                    ComparisonOperator::Gt => BinOp::Gt,
                    ComparisonOperator::Lt => BinOp::Lt,
                },
                lhs: boxed(left)?,
                rhs: boxed(right)?,
            },
            RuneExpr::ConditionalExpression {
                if_,
                ifthen,
                elsethen,
                full: true,
            } => ExprKind::If {
                cond: boxed(if_)?,
                then: boxed(ifthen)?,
                else_: boxed(elsethen)?,
            },
            RuneExpr::DefaultOperation { left, right } => ExprKind::Coalesce {
                value: boxed(left)?,
                default: boxed(right)?,
            },
            RuneExpr::ExistsExpression { modifier, argument } => {
                return self.presence(argument, Presence::Exists(*modifier), span, scope);
            }
            RuneExpr::AbsentExpression { argument } => {
                return self.presence(argument, Presence::Absent, span, scope);
            }
            RuneExpr::CountOperation { argument } => {
                self.algebra(argument, AlgebraKind::Size, span, scope)?
            }
            RuneExpr::SumOperation { argument } => {
                self.algebra(argument, AlgebraKind::Sum, span, scope)?
            }
            RuneExpr::FirstOperation { argument } => {
                self.algebra(argument, AlgebraKind::First, span, scope)?
            }
            RuneExpr::FilterOperation {
                argument,
                function: Some(function),
            } => self.inline(
                argument,
                function,
                AlgebraKind::Filter,
                "filter",
                span,
                scope,
            )?,
            RuneExpr::MapOperation {
                argument,
                function: Some(function),
            } => self.inline(argument, function, AlgebraKind::Map, "extract", span, scope)?,
            other => return Err(format!("{} cannot be typed by phero-expr", fragment(other))),
        };
        Ok(node(kind, span))
    }

    /// A lambda-less collection-algebra step (`count`, `sum`, `first`).
    fn algebra(
        &self,
        argument: &RuneExpr,
        kind: AlgebraKind,
        span: Span,
        scope: &Scope,
    ) -> Result<ExprKind, String> {
        Ok(ExprKind::Algebra {
            receiver: Box::new(self.lower(argument, span, scope)?),
            kind,
            lambda: None,
            optional_safe: false,
        })
    }

    /// A collection-algebra step with an inline function: an explicit
    /// single-parameter one (`a [body]`) or the implicit one over `item`
    /// (`[body]`, or the bare `filter body`) — `arg.filter(p => body)` /
    /// `arg.map(p => body)`. The parameter is bound in the body's scope to
    /// the receiver's element type when the receiver types as a list, so
    /// cardinality-directed constructs inside the body lower too.
    fn inline(
        &self,
        argument: &RuneExpr,
        function: &phero_rune_model::expr::InlineFunction,
        kind: AlgebraKind,
        name: &str,
        span: Span,
        scope: &Scope,
    ) -> Result<ExprKind, String> {
        let parameter = match function.parameters.as_slice() {
            [] => IMPLICIT_PARAMETER,
            [parameter] => parameter.as_str(),
            _ => {
                return Err(format!(
                    "the `{name}` inline function takes one parameter; phero-expr lambdas bind \
                     exactly one"
                ));
            }
        };
        let receiver = self.lower(argument, span, scope)?;
        let mut body_scope: Scope = scope
            .iter()
            .filter(|(bound, _)| bound != parameter)
            .cloned()
            .collect();
        if let Some(Ty::List(element)) = self.type_of(&receiver, scope) {
            body_scope.push((parameter.to_string(), *element));
        }
        let body = self.lower(&function.body, span, &body_scope)?;
        Ok(ExprKind::Algebra {
            receiver: Box::new(receiver),
            kind,
            lambda: Some((parameter.to_string(), Box::new(body))),
            optional_safe: false,
        })
    }

    /// `exists` / `single exists` / `multiple exists` / `is absent`, whose
    /// phero-expr form follows the operand's cardinality (its type in the
    /// slot's scope): an optional value tests against `null` (`x != null`,
    /// `x == null`; R2's null-safe equality), a list tests its size
    /// (`xs.size() > 0`, `== 1`, `> 1`, `== 0`). A required single value
    /// is always present, and an operand that does not type has no known
    /// cardinality: both defer, naming why.
    fn presence(
        &self,
        argument: &RuneExpr,
        presence: Presence,
        span: Span,
        scope: &Scope,
    ) -> Result<Expr, String> {
        use phero_rune_model::expr::ExistsModifier;
        let operand = self.lower(argument, span, scope)?;
        let construct = presence.construct();
        let ty = self.type_of(&operand, scope).ok_or_else(|| {
            format!("{construct}: its operand does not type, so its cardinality is unknown")
        })?;
        let int = |value| Box::new(node(ExprKind::Int(value), span));
        let size = |operand: Expr| {
            Box::new(node(
                ExprKind::Algebra {
                    receiver: Box::new(operand),
                    kind: AlgebraKind::Size,
                    lambda: None,
                    optional_safe: false,
                },
                span,
            ))
        };
        let null = || Box::new(node(ExprKind::Null, span));
        let (op, lhs, rhs) = match (&ty, presence) {
            (Ty::Option(_), Presence::Exists(ExistsModifier::None | ExistsModifier::Single)) => {
                (BinOp::Ne, Box::new(operand), null())
            }
            (Ty::Option(_), Presence::Absent) => (BinOp::Eq, Box::new(operand), null()),
            (Ty::List(_), Presence::Exists(ExistsModifier::None)) => {
                (BinOp::Gt, size(operand), int(0))
            }
            (Ty::List(_), Presence::Exists(ExistsModifier::Single)) => {
                (BinOp::Eq, size(operand), int(1))
            }
            (Ty::List(_), Presence::Exists(ExistsModifier::Multiple)) => {
                (BinOp::Gt, size(operand), int(1))
            }
            (Ty::List(_), Presence::Absent) => (BinOp::Eq, size(operand), int(0)),
            (Ty::Option(_), Presence::Exists(ExistsModifier::Multiple)) => {
                return Err(format!(
                    "{construct} on the single-valued {ty} has no phero-expr form"
                ));
            }
            _ => {
                return Err(format!(
                    "{construct} on the required {ty} has no phero-expr form (a required \
                     value is always present)"
                ));
            }
        };
        Ok(node(ExprKind::Binary { op, lhs, rhs }, span))
    }
}

/// The presence test a [`Lowering::presence`] lowers.
#[derive(Debug, Clone, Copy)]
enum Presence {
    Exists(phero_rune_model::expr::ExistsModifier),
    Absent,
}

impl Presence {
    /// The construct as the deferral warning names it.
    fn construct(self) -> &'static str {
        use phero_rune_model::expr::ExistsModifier;
        match self {
            Presence::Exists(ExistsModifier::None) => "the `exists` quantifier",
            Presence::Exists(ExistsModifier::Single) => "the `single exists` quantifier",
            Presence::Exists(ExistsModifier::Multiple) => "the `multiple exists` quantifier",
            Presence::Absent => "the `is absent` test",
        }
    }
}

/// Proves `tree` has a faithful phero-expr spelling (the wire form) before
/// it joins the body, so the printed body after the check cannot fail.
fn spellable(tree: Expr, slot: &str, span: Span) -> Result<Expr, Deferral> {
    match phero_expr::print(&tree) {
        Ok(_) => Ok(tree),
        Err(reason) => Err(Deferral {
            reason: format!("{slot}: {reason}"),
            span,
        }),
    }
}

fn spanned(value: &str, span: Span) -> Spanned<String> {
    Spanned {
        value: value.to_string(),
        span,
    }
}

/// A Rune integer literal (sign included in its text): a non-negative
/// literal is an `Int`, a negative one the unary minus over its magnitude —
/// exactly the shape phero-expr's parser gives `-5`.
fn int_literal(text: &str, span: Span) -> Result<Expr, String> {
    let (negative, digits) = split_sign(text);
    let value: i64 = digits
        .parse()
        .map_err(|_| format!("the integer literal {text} does not fit a phero-expr int"))?;
    Ok(signed(negative, node(ExprKind::Int(value), span), span))
}

/// A Rune decimal literal (sign included in its text, an exponent
/// allowed): its value as a phero-expr float, negative ones as the unary
/// minus over the magnitude. The wire spelling is the canonical one
/// (`phero_expr::print`), so `1.50` and `1.5` print alike.
fn number_literal(text: &str, span: Span) -> Result<Expr, String> {
    let (negative, digits) = split_sign(text);
    let value: f64 = digits
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
        .ok_or_else(|| format!("the number literal {text} is not a finite phero-expr float"))?;
    Ok(signed(negative, node(ExprKind::Float(value), span), span))
}

fn split_sign(text: &str) -> (bool, &str) {
    match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    }
}

fn signed(negative: bool, literal: Expr, span: Span) -> Expr {
    if negative {
        node(
            ExprKind::Unary {
                op: UnOp::Neg,
                expr: Box::new(literal),
            },
            span,
        )
    } else {
        literal
    }
}

/// A readable name for the statement fragments with no phero-expr form — the
/// deferral warning names the construct, never just "unsupported".
fn fragment(expr: &RuneExpr) -> &'static str {
    use phero_rune_model::expr::Expr as E;
    match expr {
        E::FeatureCall { feature: None, .. } => "the bare `->` projection",
        E::DeepFeatureCall { .. } => "the `->>` deep navigation",
        E::EqualityOperation { .. } => "the equality cardinality modifier",
        E::ComparisonOperation { .. } => "the comparison cardinality modifier",
        E::ContainsExpression { .. } => "the `contains` operator",
        E::DisjointExpression { .. } => "the `disjoint` operator",
        E::JoinOperation { .. } => "the `join` operator",
        E::ConditionalExpression { full: false, .. } => {
            "a conditional without `else` (phero-expr `if` requires both branches)"
        }
        E::OnlyExistsExpression { .. } => "the `only exists` quantifier",
        E::OnlyElement { .. } => "the `only-element` operation",
        E::AsKeyOperation { .. } => "the `as-key` operation",
        E::OneOfOperation { .. } => "the `one-of` operation",
        E::ChoiceOperation { .. } => "a `choice` expression",
        E::ToStringOperation { .. }
        | E::ToNumberOperation { .. }
        | E::ToIntOperation { .. }
        | E::ToTimeOperation { .. }
        | E::ToDateOperation { .. }
        | E::ToDateTimeOperation { .. }
        | E::ToZonedDateTimeOperation { .. }
        | E::ToEnumOperation { .. } => "a `to-*` conversion",
        E::SwitchOperation { .. } => "a `switch` expression",
        E::WithMetaOperation { .. } => "a `with-meta` expression",
        E::AsOperation { .. } => "an `as` cast",
        E::ThenOperation { .. } => "the `then` operator",
        E::FilterOperation { function: None, .. } => "a `filter` without a function body",
        E::MapOperation { function: None, .. } => "an `extract` without a function body",
        E::ReduceOperation { .. } => "a `reduce` expression",
        E::SortOperation { .. } => "a `sort` expression",
        E::MinOperation { .. } => "a `min` expression",
        E::MaxOperation { .. } => "a `max` expression",
        E::ConstructorExpression { .. } => "a constructor expression",
        // The literal/name/call forms are written above; this arm is
        // unreachable in practice but keeps the match exhaustive.
        _ => "this expression form",
    }
}
