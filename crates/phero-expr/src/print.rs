//! The canonical printer: a phero-expr [`Expr`] tree → its concrete syntax.
//!
//! Hosts that **construct** expression trees directly (the sigil bridge
//! lowers Rune expressions into phero-expr ASTs, never into text) still need
//! the source-text form for the wire: every expression slot of a
//! [`crate::body::RuneBody`] serializes as phero-expr source text. This
//! module is that one serialization. It is not a formatter for authored
//! text (authored slots keep their bytes); it prints trees.
//!
//! # Contract
//!
//! - **Faithful.** For every tree `print` accepts, [`crate::parse`] of the
//!   output yields the same tree, spans aside. A node with no faithful
//!   spelling is refused with a reason instead of being printed lossily: a
//!   name that is a keyword or not an identifier, a string literal carrying
//!   a line break (the lexer has no escape for one), a negative or
//!   non-finite literal (a negative number is [`ExprKind::Unary`] over a
//!   non-negative literal, exactly the parser's shape), a bare call named
//!   `date` (it would re-read as the date constructor), an operation call
//!   named like a collection-algebra operation (it would re-read as the
//!   algebra), or a lambda anywhere but an algebra argument.
//! - **Minimal parentheses.** A node is parenthesized only when its
//!   precedence level binds looser than its context requires, following the
//!   parser's level table (loosest first): `let`/lambda → `?:` → `||` →
//!   `&&` → comparisons → `+ -` → `* /` → unary → postfix/primary, all
//!   binary levels left-associative (a right operand binds one level
//!   tighter). One deliberate exception: an `if` condition prints at the
//!   `&&` level, so an `||` condition is parenthesized (`if (a || b) { … }`),
//!   the spelling the sigil bridge has always emitted.
//! - **Canonical literals.** Floats print in the shortest decimal form that
//!   reads back to the same value, always with a fractional part (`0.0`,
//!   `1.5`, `1000.0`); no exponent notation (the lexer has none). Strings
//!   escape exactly `"` and `\` (the `.mox`-family escape set).

use std::fmt::Write as _;

use crate::ast::{AlgebraKind, BinOp, Expr, ExprKind, UnOp};

/// The parser's precedence levels, loosest first. A node is parenthesized
/// when its level is below its context's minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// `let` and lambda: prefix forms at the top.
    Prefix,
    Coalesce,
    LogicOr,
    LogicAnd,
    Comparison,
    Additive,
    Multiplicative,
    Unary,
    /// Postfix chains and primaries.
    Postfix,
}

/// The words the lexer reserves: never printable as a name.
const KEYWORDS: &[&str] = &["if", "else", "let", "true", "false", "null"];

/// Prints `expr` as phero-expr source text, or names why it has no
/// faithful spelling (see the module contract).
///
/// # Errors
///
/// A reason string naming the first node with no faithful spelling.
pub fn print(expr: &Expr) -> Result<String, String> {
    let mut out = String::new();
    write(expr, Level::Prefix, &mut out)?;
    Ok(out)
}

/// The tightest level at which `expr` may appear bare.
fn level_of(expr: &Expr) -> Level {
    match &expr.kind {
        ExprKind::Let { .. } | ExprKind::Lambda { .. } => Level::Prefix,
        ExprKind::Coalesce { .. } => Level::Coalesce,
        ExprKind::Binary { op, .. } => binary_level(*op),
        ExprKind::Unary { .. } => Level::Unary,
        _ => Level::Postfix,
    }
}

fn binary_level(op: BinOp) -> Level {
    match op {
        BinOp::Or => Level::LogicOr,
        BinOp::And => Level::LogicAnd,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Level::Comparison,
        BinOp::Add | BinOp::Sub => Level::Additive,
        BinOp::Mul | BinOp::Div => Level::Multiplicative,
    }
}

/// The level one tighter than `level` (a left-associative chain's right
/// operand), saturating at the tightest.
fn tighter(level: Level) -> Level {
    match level {
        Level::Prefix => Level::Coalesce,
        Level::Coalesce => Level::LogicOr,
        Level::LogicOr => Level::LogicAnd,
        Level::LogicAnd => Level::Comparison,
        Level::Comparison => Level::Additive,
        Level::Additive => Level::Multiplicative,
        Level::Multiplicative => Level::Unary,
        Level::Unary | Level::Postfix => Level::Postfix,
    }
}

/// Writes `expr`, parenthesized when its level binds looser than `min`.
fn write(expr: &Expr, min: Level, out: &mut String) -> Result<(), String> {
    if matches!(expr.kind, ExprKind::Lambda { .. }) {
        return Err(
            "a lambda prints only as a collection-algebra argument (`xs.map(x => …)`)".to_string(),
        );
    }
    if level_of(expr) < min {
        out.push('(');
        write_bare(expr, out)?;
        out.push(')');
        Ok(())
    } else {
        write_bare(expr, out)
    }
}

#[allow(clippy::too_many_lines)]
fn write_bare(expr: &Expr, out: &mut String) -> Result<(), String> {
    match &expr.kind {
        ExprKind::Int(value) => {
            if *value < 0 {
                return Err(format!(
                    "the negative literal {value} prints as a unary minus over its magnitude"
                ));
            }
            let _ = write!(out, "{value}");
        }
        ExprKind::Float(value) => write_float(*value, out)?,
        ExprKind::String(value) => write_string(value, out)?,
        ExprKind::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        ExprKind::Null => out.push_str("null"),
        ExprKind::Date { text, .. } => {
            out.push_str("date(");
            write_string(text, out)?;
            out.push(')');
        }
        ExprKind::Name(name) => write_name(name, out)?,
        ExprKind::FeatureAccess {
            receiver,
            name,
            optional_safe,
        } => {
            write(receiver, Level::Postfix, out)?;
            out.push_str(if *optional_safe { "?." } else { "." });
            write_name(&name.value, out)?;
        }
        ExprKind::Coalesce { value, default } => {
            write(value, Level::Coalesce, out)?;
            out.push_str(" ?: ");
            write(default, Level::LogicOr, out)?;
        }
        ExprKind::Call {
            receiver,
            name,
            args,
            optional_safe,
        } => {
            if AlgebraKind::from_name(&name.value).is_some() {
                return Err(format!(
                    "an operation call named `{}` would read back as the collection algebra",
                    name.value
                ));
            }
            write(receiver, Level::Postfix, out)?;
            out.push_str(if *optional_safe { "?." } else { "." });
            write_name(&name.value, out)?;
            write_args(args, out)?;
        }
        ExprKind::FunctionCall { name, args } => {
            if name.value == "date" {
                return Err(
                    "a bare call named `date` would read back as the date constructor".to_string(),
                );
            }
            write_name(&name.value, out)?;
            write_args(args, out)?;
        }
        ExprKind::Algebra {
            receiver,
            kind,
            lambda,
            optional_safe,
        } => {
            write(receiver, Level::Postfix, out)?;
            out.push_str(if *optional_safe { "?." } else { "." });
            let _ = write!(out, "{kind}(");
            match (kind, lambda) {
                (AlgebraKind::Size | AlgebraKind::Sum, None) | (AlgebraKind::First, None) => {}
                (AlgebraKind::Size | AlgebraKind::Sum, Some(_)) => {
                    return Err(format!("collection algebra `{kind}` takes no lambda"));
                }
                (_, Some((param, body))) => {
                    write_name(param, out)?;
                    out.push_str(" => ");
                    write(body, Level::Prefix, out)?;
                }
                (_, None) => {
                    return Err(format!("collection algebra `{kind}` requires a lambda"));
                }
            }
            out.push(')');
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let level = binary_level(*op);
            write(lhs, level, out)?;
            let _ = write!(out, " {op} ");
            write(rhs, tighter(level), out)?;
        }
        ExprKind::Unary { op, expr: operand } => {
            out.push_str(match op {
                UnOp::Not => "!",
                UnOp::Neg => "-",
            });
            write(operand, Level::Unary, out)?;
        }
        ExprKind::If { cond, then, else_ } => {
            out.push_str("if ");
            write(cond, Level::LogicAnd, out)?;
            out.push_str(" { ");
            write(then, Level::Prefix, out)?;
            out.push_str(" } else { ");
            write(else_, Level::Prefix, out)?;
            out.push_str(" }");
        }
        ExprKind::Let { name, init, body } => {
            out.push_str("let ");
            write_name(&name.value, out)?;
            out.push_str(" = ");
            write(init, Level::Prefix, out)?;
            out.push_str("; ");
            write(body, Level::Prefix, out)?;
        }
        ExprKind::Lambda { .. } => unreachable!("refused by `write`"),
        ExprKind::ListLiteral(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write(item, Level::Prefix, out)?;
            }
            out.push(']');
        }
    }
    Ok(())
}

fn write_args(args: &[Expr], out: &mut String) -> Result<(), String> {
    out.push('(');
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        write(arg, Level::Prefix, out)?;
    }
    out.push(')');
    Ok(())
}

/// `true` when `name` lexes as exactly one identifier token.
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&name)
}

fn write_name(name: &str, out: &mut String) -> Result<(), String> {
    if !is_identifier(name) {
        return Err(format!("`{name}` is not a phero-expr identifier"));
    }
    out.push_str(name);
    Ok(())
}

fn write_string(value: &str, out: &mut String) -> Result<(), String> {
    if value.contains(['\n', '\r']) {
        return Err(
            "a string literal carrying a line break has no phero-expr spelling".to_string(),
        );
    }
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            other => out.push(other),
        }
    }
    out.push('"');
    Ok(())
}

fn write_float(value: f64, out: &mut String) -> Result<(), String> {
    if !value.is_finite() || value.is_sign_negative() {
        return Err(format!(
            "the float literal {value} has no phero-expr spelling (literals are finite and \
             non-negative; a negative number is a unary minus)"
        ));
    }
    // `Display` for f64 is the shortest round-tripping decimal and never
    // uses exponent notation; the lexer needs digits on both sides of `.`.
    let text = value.to_string();
    out.push_str(&text);
    if !text.contains('.') {
        out.push_str(".0");
    }
    Ok(())
}
