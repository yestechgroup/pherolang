//! The function body targets (the module contract's rule 8): the verbatim
//! `"rosetta"` text and the checked `"rune"` statement body.

use phero_expr::body::{
    BodyBinding, BodyDispatch, BodyGuard, BodyOutput, BodyStep, GuardPhase, RuneBody,
};
use phero_ir as ir;
use phero_rune_model::expr::Expr as SigilExpr;
use phero_rune_model::ModelFile;
use phero_syntax::Span;

use super::lowering::{BuiltinDef, Lowerer};
use super::BUILTIN_NAMESPACE;
use crate::diagnostic::Diagnostic;

impl Lowerer<'_> {
    /// Attaches the declaration's verbatim Rune source — sliced out of the
    /// file's retained text by its span — as the `"rosetta"` body target,
    /// ends-trimmed (contract rule 8): sigil element spans consume trailing
    /// whitespace, so the raw slice typically ends with the declaration's
    /// trailing blank line and the artifact does not carry it. Interior
    /// indentation and whitespace are never reformatted, and the IR never
    /// parses the text (wire contract rule 15).
    pub(super) fn with_rosetta_body(
        &self,
        file: &ModelFile,
        span: sigil_diag::Span,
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
    /// statements in the sigil AST, so `"rune"` never appears for one.
    ///
    /// Deferral contract: when a statement fragment has no phero-expr form or
    /// the body fails its typecheck, NO `"rune"` body is attached and ONE
    /// warning names the function and the failing slot. The verbatim
    /// `"rosetta"` text and the operation itself are untouched — the
    /// backend keeps its stub for the function.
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
            Err(reason) => {
                self.warnings.push((
                    file.name.clone(),
                    Diagnostic::warning(
                        format!(
                            "function '{}' lowers without a \"rune\" body: {reason}",
                            function.name
                        ),
                        Some(Span::from(function.span.start..function.span.end)),
                    )
                    .with_help(
                        "the statement stays in the verbatim \"rosetta\" body; the backend \
                         keeps its stub (docs/RUNE-BODIES.md deferral contract)",
                    ),
                ));
            }
        }
    }

    /// Builds the [`RuneBody`] for one function: the AST statement
    /// collections in source order, every expression translated to
    /// phero-expr text, then the whole body type-checked against the lowered
    /// namespace context (`phero_expr::body::check_body`). The first failure
    /// — translation or typing — defers with a slot-tagged reason.
    fn lower_rune_body(
        &self,
        function: &phero_rune_model::Function,
        operation: &ir::Operation,
        output: &phero_rune_model::Attribute,
    ) -> Result<RuneBody, String> {
        let mut body = RuneBody::default();

        // The dispatch head leads: the synthetic pre guard pinning the
        // branch (`attr == VALUE`), named after the head's value.
        let mut dispatch_enum = None;
        if let Some(head) = &function.dispatch {
            let attribute = operation
                .params
                .iter()
                .find(|param| param.name == head.attribute)
                .ok_or_else(|| {
                    format!(
                        "dispatch head '{}' is not an input of the function",
                        head.attribute
                    )
                })?;
            match &attribute.type_ {
                ir::TypeRef::Enum { .. } => {
                    dispatch_enum = Some(attribute.type_.clone());
                    body.guards.push(BodyGuard {
                        expr: format!("{} == {}", head.attribute, head.value),
                        name: Some(head.value.clone()),
                        phase: GuardPhase::Pre,
                    });
                }
                _ => {
                    return Err(format!(
                        "dispatch head '{}' does not lower to an enum",
                        head.attribute
                    ));
                }
            }
        }

        // Conditions → pre guards, post-conditions → post guards, in
        // written order. (Sigil types may carry unnamed conditions; a
        // function condition keeps whatever name it has.)
        for (condition, phase) in function
            .conditions
            .iter()
            .map(|condition| (condition, GuardPhase::Pre))
            .chain(
                function
                    .post_conditions
                    .iter()
                    .map(|condition| (condition, GuardPhase::Post)),
            )
        {
            let slot = match &condition.name {
                Some(name) => format!("guard '{name}'"),
                None => "unnamed guard".to_string(),
            };
            body.guards.push(BodyGuard {
                expr: translate_slot(&condition.expression, &slot)?,
                name: condition.name.clone(),
                phase,
            });
        }

        // Aliases → bindings, in declaration order.
        for shortcut in &function.shortcuts {
            let slot = format!("binding '{}'", shortcut.name);
            body.bindings.push(BodyBinding {
                name: shortcut.name.clone(),
                expr: translate_slot(&shortcut.expression, &slot)?,
            });
        }

        // set/add statements → steps, in declaration order; the slot label
        // mirrors the checker's (the root and its `->` path).
        for statement in &function.operations {
            let kind = if statement.add { "add" } else { "set" };
            let slot = if statement.path.is_empty() {
                format!("{kind} '{}'", statement.assign_root)
            } else {
                let path = statement
                    .path
                    .iter()
                    .map(|segment| segment.feature.as_str())
                    .collect::<Vec<_>>()
                    .join("->");
                format!("{kind} '{}->{}'", statement.assign_root, path)
            };
            let step = if statement.add {
                BodyStep::Add {
                    root: statement.assign_root.clone(),
                    path: statement
                        .path
                        .iter()
                        .map(|segment| segment.feature.clone())
                        .collect(),
                    expr: translate_slot(&statement.expression, &slot)?,
                }
            } else {
                BodyStep::Set {
                    root: statement.assign_root.clone(),
                    path: statement
                        .path
                        .iter()
                        .map(|segment| segment.feature.clone())
                        .collect(),
                    expr: translate_slot(&statement.expression, &slot)?,
                }
            };
            body.steps.push(step);
        }

        // Typecheck the whole body against the lowered namespace context:
        // the inputs are the named roots, the output slot is reachable by
        // its written name (post guards and steps), and the dispatch value
        // binds in the pre-guard scope.
        let context = self.body_context();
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
        phero_expr::body::check_body(
            &context,
            &operation.params,
            Some(output_ref),
            dispatch,
            &body,
        )
        .map_err(|errors| {
            let first = &errors[0];
            format!("{}: {}", first.slot, first.message)
        })?;
        Ok(body)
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

/// Translates one statement fragment to phero-expr source text, tagging any
/// unmappable construct with the slot it occurred in.
fn translate_slot(expr: &SigilExpr, slot: &str) -> Result<String, String> {
    translate_expr(expr).map_err(|reason| format!("{slot}: {reason}"))
}

/// The phero-expr parse levels the translator emits into, loosest first. A
/// node is parenthesized when its level is below the context's minimum;
/// left-associative chains let the right operand bind one level tighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ExprLevel {
    LogicOr,
    LogicAnd,
    Comparison,
    Additive,
    Multiplicative,
    Postfix,
}

/// Translates a sigil statement expression into phero-expr source text —
/// the shared expression language's concrete syntax (`.` navigation,
/// `==`/`!=`, `&&`/`||`, `true`/`false`, `if c { t } else { e }`,
/// `param => body` lambdas, `.size()/.sum()/.first()/.filter/.map`
/// algebra). Constructs with no phero-expr form (quantifiers, deep
/// navigation, `switch`, ...) return a named reason: the deferral contract
/// keeps the statement in the verbatim `"rosetta"` body.
fn translate_expr(expr: &SigilExpr) -> Result<String, String> {
    let mut out = String::new();
    write_expr(expr, ExprLevel::LogicOr, &mut out)?;
    Ok(out)
}

/// Writes `expr`, parenthesizing when its level binds looser than `min`.
fn write_expr(expr: &SigilExpr, min: ExprLevel, out: &mut String) -> Result<(), String> {
    if level_of(expr) < min {
        out.push('(');
        write_bare(expr, out)?;
        out.push(')');
        return Ok(());
    }
    write_bare(expr, out)
}

/// The tightest level at which this node may appear bare.
fn level_of(expr: &SigilExpr) -> ExprLevel {
    match expr {
        SigilExpr::LogicalOperation {
            operator: phero_rune_model::expr::LogicalOperator::Or,
            ..
        } => ExprLevel::LogicOr,
        SigilExpr::LogicalOperation { .. } => ExprLevel::LogicAnd,
        SigilExpr::EqualityOperation { .. }
        | SigilExpr::ComparisonOperation { .. }
        | SigilExpr::ContainsExpression { .. } => ExprLevel::Comparison,
        SigilExpr::ArithmeticOperation {
            operator:
                phero_rune_model::expr::ArithmeticOperator::Add
                | phero_rune_model::expr::ArithmeticOperator::Subtract,
            ..
        } => ExprLevel::Additive,
        SigilExpr::ArithmeticOperation { .. } => ExprLevel::Multiplicative,
        SigilExpr::ConditionalExpression { .. } => ExprLevel::Postfix,
        _ => ExprLevel::Postfix,
    }
}

/// Writes `expr` without surrounding parentheses (its context already
/// allows its level).
#[allow(clippy::too_many_lines)]
fn write_bare(expr: &SigilExpr, out: &mut String) -> Result<(), String> {
    use phero_rune_model::expr::{
        ArithmeticOperator, ComparisonOperator, EqualityOperator, LogicalOperator,
    };
    match expr {
        SigilExpr::BooleanLiteral { value } => {
            out.push_str(if *value { "true" } else { "false" });
        }
        SigilExpr::StringLiteral { value } => {
            out.push('"');
            for character in value.chars() {
                match character {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    other => out.push(other),
                }
            }
            out.push('"');
        }
        SigilExpr::IntLiteral { text } | SigilExpr::NumberLiteral { text } => {
            out.push_str(text);
        }
        SigilExpr::SymbolReference {
            symbol,
            explicit_arguments: false,
            ..
        } => {
            out.push_str(symbol);
        }
        SigilExpr::SymbolReference {
            symbol,
            explicit_arguments: true,
            raw_args,
        } => {
            out.push_str(symbol);
            out.push('(');
            for (index, arg) in raw_args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_expr(arg, ExprLevel::LogicOr, out)?;
            }
            out.push(')');
        }
        SigilExpr::FeatureCall {
            receiver,
            feature: Some(feature),
        } => {
            write_expr(receiver, ExprLevel::Postfix, out)?;
            out.push('.');
            out.push_str(feature);
        }
        SigilExpr::ArithmeticOperation {
            operator,
            left,
            right,
        } => {
            let (spelling, level) = match operator {
                ArithmeticOperator::Add => ("+", ExprLevel::Additive),
                ArithmeticOperator::Subtract => ("-", ExprLevel::Additive),
                ArithmeticOperator::Multiply => ("*", ExprLevel::Multiplicative),
                ArithmeticOperator::Divide => ("/", ExprLevel::Multiplicative),
            };
            write_operand(level, left, right, spelling, out)?;
        }
        SigilExpr::LogicalOperation {
            operator,
            left,
            right,
        } => {
            let (spelling, level) = match operator {
                LogicalOperator::And => ("&&", ExprLevel::LogicAnd),
                LogicalOperator::Or => ("||", ExprLevel::LogicOr),
            };
            write_operand(level, left, right, spelling, out)?;
        }
        SigilExpr::EqualityOperation {
            operator,
            card_mod: phero_rune_model::expr::CardinalityModifier::None,
            left,
            right,
        } => {
            let spelling = match operator {
                EqualityOperator::Eq => "==",
                EqualityOperator::NotEq => "!=",
            };
            write_operand(ExprLevel::Comparison, left, right, spelling, out)?;
        }
        SigilExpr::ComparisonOperation {
            operator,
            card_mod: phero_rune_model::expr::CardinalityModifier::None,
            left,
            right,
        } => {
            let spelling = match operator {
                ComparisonOperator::Ge => ">=",
                ComparisonOperator::Le => "<=",
                ComparisonOperator::Gt => ">",
                ComparisonOperator::Lt => "<",
            };
            write_operand(ExprLevel::Comparison, left, right, spelling, out)?;
        }
        SigilExpr::ConditionalExpression {
            if_,
            ifthen,
            elsethen,
            full: true,
        } => {
            // A phero-expr `if` is a primary in braces, so it never needs
            // parenthesizing; the branches are delimited by the braces too.
            out.push_str("if ");
            write_expr(if_, ExprLevel::LogicAnd, out)?;
            out.push_str(" { ");
            write_expr(ifthen, ExprLevel::LogicOr, out)?;
            out.push_str(" } else { ");
            write_expr(elsethen, ExprLevel::LogicOr, out)?;
            out.push_str(" }");
        }
        SigilExpr::CountOperation { argument } => {
            write_expr(argument, ExprLevel::Postfix, out)?;
            out.push_str(".size()");
        }
        SigilExpr::SumOperation { argument } => {
            write_expr(argument, ExprLevel::Postfix, out)?;
            out.push_str(".sum()");
        }
        SigilExpr::FirstOperation { argument } => {
            write_expr(argument, ExprLevel::Postfix, out)?;
            out.push_str(".first()");
        }
        SigilExpr::FilterOperation {
            argument,
            function: Some(function),
        } => {
            write_inline(argument, function, "filter", out)?;
        }
        SigilExpr::MapOperation {
            argument,
            function: Some(function),
        } => {
            write_inline(argument, function, "map", out)?;
        }
        other => return Err(format!("{} cannot be typed by phero-expr", fragment(other))),
    }
    Ok(())
}

/// One left-associative binary operator at `level`.
fn write_operand(
    level: ExprLevel,
    left: &SigilExpr,
    right: &SigilExpr,
    spelling: &str,
    out: &mut String,
) -> Result<(), String> {
    write_expr(left, level, out)?;
    out.push(' ');
    out.push_str(spelling);
    out.push(' ');
    write_expr(right, next_level(level), out)
}

/// The level one above `level` (the right operand of a left-associative
/// chain), saturating at the tightest.
fn next_level(level: ExprLevel) -> ExprLevel {
    match level {
        ExprLevel::LogicOr => ExprLevel::LogicAnd,
        ExprLevel::LogicAnd => ExprLevel::Comparison,
        ExprLevel::Comparison => ExprLevel::Additive,
        ExprLevel::Additive => ExprLevel::Multiplicative,
        ExprLevel::Multiplicative | ExprLevel::Postfix => ExprLevel::Postfix,
    }
}

/// A collection-algebra step with an explicit single-parameter inline
/// function: `arg.filter(p => body)` / `arg.map(p => body)`.
fn write_inline(
    argument: &SigilExpr,
    function: &phero_rune_model::expr::InlineFunction,
    name: &str,
    out: &mut String,
) -> Result<(), String> {
    let parameters = &function.parameters;
    let body = &function.body;
    let [parameter] = parameters.as_slice() else {
        return Err(format!(
            "the `{name}` inline function takes one parameter; phero-expr lambdas bind exactly \
             one"
        ));
    };
    write_expr(argument, ExprLevel::Postfix, out)?;
    out.push('.');
    out.push_str(name);
    out.push('(');
    out.push_str(parameter);
    out.push_str(" => ");
    write_expr(body, ExprLevel::LogicOr, out)?;
    out.push(')');
    Ok(())
}

/// A readable name for the statement fragments with no phero-expr form — the
/// deferral warning names the construct, never just "unsupported".
fn fragment(expr: &SigilExpr) -> &'static str {
    use phero_rune_model::expr::Expr as E;
    match expr {
        E::ImplicitVariable => "the implicit `item` variable",
        E::SymbolReference {
            explicit_arguments: true,
            ..
        } => "the argument-less form of this call",
        E::FeatureCall { feature: None, .. } => "the bare `->` projection",
        E::DeepFeatureCall { .. } => "the `->>` deep navigation",
        E::EqualityOperation { .. } => "the equality cardinality modifier",
        E::ComparisonOperation { .. } => "the comparison cardinality modifier",
        E::ContainsExpression { .. } => "the `contains` operator",
        E::DisjointExpression { .. } => "the `disjoint` operator",
        E::DefaultOperation { .. } => "the `default` operator",
        E::JoinOperation { .. } => "the `join` operator",
        E::ConditionalExpression { full: false, .. } => {
            "a conditional without `else` (phero-expr `if` requires both branches)"
        }
        E::OnlyExistsExpression { .. } => "the `only exists` quantifier",
        E::ExistsExpression { .. } => "the `exists` quantifier",
        E::AbsentExpression { .. } => "the `is absent` test",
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
        E::FilterOperation { function: None, .. } => {
            "an implicit (bracket-less) `filter` body; phero-expr lambdas are explicit"
        }
        E::MapOperation { function: None, .. } => {
            "an implicit (bracket-less) `extract` body; phero-expr lambdas are explicit"
        }
        E::ReduceOperation { .. } => "a `reduce` expression",
        E::SortOperation { .. } => "a `sort` expression",
        E::MinOperation { .. } => "a `min` expression",
        E::MaxOperation { .. } => "a `max` expression",
        E::ListLiteral { .. } => "a list literal",
        E::ConstructorExpression { .. } => "a constructor expression",
        // The literal/name/call forms are written above; this arm is
        // unreachable in practice but keeps the match exhaustive.
        _ => "this expression form",
    }
}
