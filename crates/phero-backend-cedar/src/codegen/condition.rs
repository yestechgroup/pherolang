//! The phero-expr -> Cedar condition renderer: the translatable subset
//! only; every unmappable construct is a named generate-time error.
//!
//! Rendering is type-directed for one reason: Cedar's `decimal` extension
//! (pherolang#470) has no infix comparison operators. A comparison with a
//! decimal operand renders `==`/`!=` as operators but `<`/`<=`/`>`/`>=` as
//! the `lessThan`/`lessThanOrEqual`/`greaterThan`/`greaterThanOrEqual`
//! methods, float literals render `decimal("…")`, and an integer literal
//! beside a decimal is promoted to `decimal("N.0")`.
use super::mapping::{attribute_type, CedarType};
use phero_expr::{BinOp, Expr, ExprKind, UnOp};
use phero_ir::ClassDef;

/// The largest integer part a Cedar `decimal` holds (its range is
/// `i64::MAX / 10^4`, i.e. `922337203685477.5807`).
const DECIMAL_MAX_INTEGER_PART: u64 = 922_337_203_685_477;

/// The most fractional digits a Cedar `decimal` carries.
const DECIMAL_MAX_FRACTION_DIGITS: usize = 4;

/// Parses a stored `when` condition and renders it as a Cedar `when { ... }`
/// clause body (the braces themselves are added by the caller).
pub(super) fn condition_text(
    capability: &str,
    class: &ClassDef,
    source: &str,
) -> anyhow::Result<String> {
    let parsed = phero_expr::parse(source);
    match parsed.ast {
        Some(ast) if parsed.errors.is_empty() => emit_condition(&ast, capability, class),
        _ => anyhow::bail!(
            "capability `{capability}`: `when` condition is not valid pherolang \
             syntax; the driver must have rejected it"
        ),
    }
}

/// Renders one condition expression as fully parenthesized Cedar, refusing
/// every construct outside the decidable subset.
pub(super) fn emit_condition(
    expr: &Expr,
    capability: &str,
    class: &ClassDef,
) -> anyhow::Result<String> {
    Ok(Renderer { capability, class }.emit(expr)?.text)
}

/// The static type of a rendered sub-expression, as far as rendering needs
/// it: decimal operands change the comparison spelling, and integer
/// literals beside them are promoted.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ty {
    /// A `Long`-typed expression; `literal` holds the value of an integer
    /// literal (possibly negated), which may be promoted to a decimal.
    Long { literal: Option<i128> },
    /// A `decimal`-typed expression; `literal` holds a float literal's
    /// value (possibly negated) so a negation folds into the literal.
    Decimal { literal: Option<f64> },
    /// Anything else (booleans, strings, records).
    Other,
}

/// One rendered sub-expression.
struct Rendered {
    text: String,
    ty: Ty,
}

impl Rendered {
    fn other(text: String) -> Self {
        Self {
            text,
            ty: Ty::Other,
        }
    }
}

struct Renderer<'a> {
    capability: &'a str,
    class: &'a ClassDef,
}

impl Renderer<'_> {
    fn reject(&self, construct: &str) -> anyhow::Error {
        anyhow::anyhow!(
            "capability `{}`: `when` condition uses {construct}, which has no \
             Cedar mapping",
            self.capability
        )
    }

    fn emit(&self, expr: &Expr) -> anyhow::Result<Rendered> {
        match &expr.kind {
            ExprKind::Int(value) => Ok(Rendered {
                text: value.to_string(),
                ty: Ty::Long {
                    literal: Some(i128::from(*value)),
                },
            }),
            // Float literals are Cedar decimals (pherolang#470); the four
            // fractional digits and the range are checked here.
            ExprKind::Float(value) => Ok(Rendered {
                text: self.decimal_literal(*value)?,
                ty: Ty::Decimal {
                    literal: Some(*value),
                },
            }),
            ExprKind::String(text) => Ok(Rendered::other(cedar_string_literal(text))),
            ExprKind::Bool(value) => Ok(Rendered::other(value.to_string())),
            ExprKind::Null => Err(self.reject("`null`")),
            // Dates have no Cedar representation: the type has no Cedar
            // counterpart, so both the constructor and date-typed
            // attributes (refused at the `Name` arm below) are
            // generate-time errors naming the capability.
            ExprKind::Date { .. } => Err(self.reject("a date literal")),
            ExprKind::Name(name) => match attribute_type(self.class, name) {
                Some(cedar_type) => Ok(Rendered {
                    text: format!("resource.{name}"),
                    ty: match cedar_type {
                        CedarType::Long => Ty::Long { literal: None },
                        CedarType::Decimal => Ty::Decimal { literal: None },
                        CedarType::String | CedarType::Boolean => Ty::Other,
                    },
                }),
                None => Err(anyhow::anyhow!(
                    "capability `{}`: `when` condition references `{name}`, \
                     which is not a primitive attribute of `{}`",
                    self.capability,
                    self.class.name
                )),
            },
            ExprKind::Unary { op, expr } => {
                let inner = self.emit(expr)?;
                Ok(match (op, inner.ty) {
                    (UnOp::Not, _) => Rendered::other(format!("!({})", inner.text)),
                    (UnOp::Neg, Ty::Long { literal }) => Rendered {
                        text: format!("-({})", inner.text),
                        ty: Ty::Long {
                            literal: literal.map(|value| -value),
                        },
                    },
                    // A negated float literal folds into the literal;
                    // Cedar has no negation on decimal values.
                    (
                        UnOp::Neg,
                        Ty::Decimal {
                            literal: Some(value),
                        },
                    ) => Rendered {
                        text: self.decimal_literal(-value)?,
                        ty: Ty::Decimal {
                            literal: Some(-value),
                        },
                    },
                    (UnOp::Neg, Ty::Decimal { literal: None }) => {
                        return Err(self.reject("negation of a decimal value"));
                    }
                    (UnOp::Neg, Ty::Other) => Rendered::other(format!("-({})", inner.text)),
                })
            }
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs),
            ExprKind::FeatureAccess {
                receiver,
                name,
                optional_safe,
            } => {
                if *optional_safe {
                    return Err(self.reject("`?.`"));
                }
                let receiver = self.emit(receiver)?;
                Ok(Rendered::other(format!("{}.{}", receiver.text, name.value)))
            }
            ExprKind::Coalesce { .. } => Err(self.reject("`?:`")),
            ExprKind::Call { .. } => Err(self.reject("an operation call")),
            ExprKind::FunctionCall { .. } => Err(self.reject("a free-function call")),
            ExprKind::Algebra { kind, .. } => {
                Err(self.reject(&format!("collection algebra `{kind}`")))
            }
            ExprKind::If { .. } => Err(self.reject("`if`")),
            ExprKind::Let { .. } => Err(self.reject("`let`")),
            ExprKind::Lambda { .. } => Err(self.reject("a lambda")),
            ExprKind::ListLiteral(_) => Err(self.reject("list literals")),
        }
    }

    fn binary(&self, op: BinOp, lhs: &Expr, rhs: &Expr) -> anyhow::Result<Rendered> {
        // Cedar has no division operator at all (Long or decimal), so `/`
        // is refused by name rather than emitted as unparsable text.
        if op == BinOp::Div {
            return Err(self.reject("division (`/`)"));
        }
        let lhs = self.emit(lhs)?;
        let rhs = self.emit(rhs)?;
        let decimal = matches!(lhs.ty, Ty::Decimal { .. }) || matches!(rhs.ty, Ty::Decimal { .. });
        if !decimal {
            let ty = match (op.is_arithmetic(), lhs.ty, rhs.ty) {
                (true, Ty::Long { .. }, Ty::Long { .. }) => Ty::Long { literal: None },
                _ => Ty::Other,
            };
            return Ok(Rendered {
                text: format!("({} {op} {})", lhs.text, rhs.text),
                ty,
            });
        }
        if op.is_arithmetic() {
            return Err(self.reject("arithmetic on a decimal value"));
        }
        if !(op.is_equality() || op.is_relational()) {
            // `&&`/`||` over a decimal operand cannot typecheck; render it
            // and let strict validation name the mismatch.
            return Ok(Rendered::other(format!("({} {op} {})", lhs.text, rhs.text)));
        }
        let lhs = self.as_decimal(lhs)?;
        let rhs = self.as_decimal(rhs)?;
        let method = match op {
            BinOp::Lt => "lessThan",
            BinOp::Le => "lessThanOrEqual",
            BinOp::Gt => "greaterThan",
            BinOp::Ge => "greaterThanOrEqual",
            _ => return Ok(Rendered::other(format!("({lhs} {op} {rhs})"))),
        };
        Ok(Rendered::other(format!("{lhs}.{method}({rhs})")))
    }

    /// A comparison operand as decimal text: decimals as rendered, an
    /// integer literal promoted to `decimal("N.0")`, anything else refused
    /// (Cedar cannot convert a `Long` value to a decimal).
    fn as_decimal(&self, operand: Rendered) -> anyhow::Result<String> {
        match operand.ty {
            Ty::Decimal { .. } => Ok(operand.text),
            Ty::Long {
                literal: Some(value),
            } => {
                if value.unsigned_abs() > u128::from(DECIMAL_MAX_INTEGER_PART) {
                    return Err(self.reject(&format!(
                        "the integer `{value}` beside a decimal, outside Cedar's \
                         decimal range"
                    )));
                }
                Ok(format!("decimal(\"{value}.0\")"))
            }
            Ty::Long { literal: None } => {
                Err(self.reject("a comparison between a decimal and an integer value"))
            }
            Ty::Other => Err(self.reject("a comparison between a decimal and a non-number")),
        }
    }

    /// Renders a float literal as a Cedar `decimal("…")` constructor,
    /// refusing values Cedar's decimal cannot hold exactly: more than four
    /// fractional digits, or an integer part beyond its range.
    fn decimal_literal(&self, value: f64) -> anyhow::Result<String> {
        if !value.is_finite() {
            return Err(self.reject("a non-finite float literal"));
        }
        // `f64`'s `Display` is the shortest round-trip spelling and never
        // uses an exponent.
        let mut text = value.to_string();
        let (integer, fraction) = match text.split_once('.') {
            Some((integer, fraction)) => (integer.to_string(), fraction.to_string()),
            None => (text.clone(), String::new()),
        };
        if fraction.len() > DECIMAL_MAX_FRACTION_DIGITS {
            return Err(self.reject(&format!(
                "the decimal literal `{text}` with more than four fractional digits \
                 (Cedar's decimal precision)"
            )));
        }
        let magnitude = integer.trim_start_matches('-');
        if magnitude
            .parse::<u64>()
            .map_or(true, |integer| integer > DECIMAL_MAX_INTEGER_PART)
        {
            return Err(self.reject(&format!(
                "the decimal literal `{text}`, outside Cedar's decimal range"
            )));
        }
        if fraction.is_empty() {
            text.push_str(".0");
        }
        Ok(format!("decimal(\"{text}\")"))
    }
}

/// Renders `text` as a Cedar string literal, escaping backslashes and
/// quotes.
pub(super) fn cedar_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(character),
        }
    }
    out.push('"');
    out
}
