//! The phero-expr -> Cedar condition renderer: the translatable subset
//! only; every unmappable construct is a named generate-time error.
//!
//! Rendering is type-directed for one reason: Cedar's `decimal` extension
//! (pherolang#470) has no infix comparison operators. A comparison with a
//! decimal operand renders `==`/`!=` as operators but `<`/`<=`/`>`/`>=` as
//! the `lessThan`/`lessThanOrEqual`/`greaterThan`/`greaterThanOrEqual`
//! methods, float literals render `decimal("…")`, and an integer literal
//! beside a decimal is promoted to `decimal("N.0")`.
use std::cell::Cell;

use super::mapping::{attribute_type, grant_attribute_type, CedarType};
use phero_expr::{BinOp, Expr, ExprKind, UnOp};
use phero_ir::{ClassDef, Feature, Model};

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
    let renderer = Renderer {
        capability,
        keyword: "when",
        names: Names::Resource(class),
        today: Cell::new(false),
    };
    Ok(renderer.emit(expr)?.text)
}

/// A rendered data-backed delegation `while` condition (pherolang#501).
pub(super) struct WhileCondition {
    /// The Cedar text, fully parenthesized.
    pub(super) text: String,
    /// The grant-record attributes the condition reads, in first-use order.
    pub(super) attributes: Vec<(String, CedarType)>,
    /// Whether it reads the host-supplied `today` (`context.today`).
    pub(super) reads_today: bool,
}

/// Renders a delegation `while` condition over the grant record held at
/// `root` (`context.delegations.<Name>`): bare names are the record's
/// stored single-valued primitive, `date` (Cedar `datetime`), or enum
/// (Cedar `String`) attributes, `Enum.Literal` renders the literal's name,
/// and `today` is `context.today`. `delegation` names the error context.
pub(super) fn while_condition(
    delegation: &str,
    root: &str,
    features: &[Feature],
    model: &Model,
    source: &str,
) -> anyhow::Result<WhileCondition> {
    let parsed = phero_expr::parse(source);
    let ast = match parsed.ast {
        Some(ast) if parsed.errors.is_empty() => ast,
        _ => anyhow::bail!(
            "delegation `{delegation}`: `while` condition is not valid pherolang \
             syntax; the driver must have rejected it"
        ),
    };
    let read = std::cell::RefCell::new(Vec::new());
    let renderer = Renderer {
        capability: delegation,
        keyword: "while",
        names: Names::Grant {
            root,
            features,
            model,
            read: &read,
        },
        today: Cell::new(false),
    };
    let text = renderer.emit(&ast)?.text;
    let reads_today = renderer.today.get();
    Ok(WhileCondition {
        text,
        attributes: read.into_inner(),
        reads_today,
    })
}

/// What a bare name in a condition denotes.
enum Names<'a> {
    /// A grant-entry `when`: the resource's primitive attributes.
    Resource(&'a ClassDef),
    /// A delegation `while` (pherolang#501): the grant record's attributes
    /// under `root`, enum literals, and `today`.
    Grant {
        root: &'a str,
        features: &'a [Feature],
        model: &'a Model,
        read: &'a std::cell::RefCell<Vec<(String, CedarType)>>,
    },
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
    /// A `datetime`-typed expression (a `date` attribute, a date literal,
    /// or `today`; pherolang#501): Cedar overloads `<`/`<=`/`>`/`>=` for it.
    DateTime,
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
    /// The capability (or, for `while`, the delegation) errors name.
    capability: &'a str,
    /// The condition keyword errors name: `when` or `while`.
    keyword: &'a str,
    names: Names<'a>,
    /// Set once the condition reads `today`.
    today: Cell<bool>,
}

impl Renderer<'_> {
    fn reject(&self, construct: &str) -> anyhow::Error {
        anyhow::anyhow!(
            "{} `{}`: `{}` condition uses {construct}, which has no \
             Cedar mapping",
            self.subject(),
            self.capability,
            self.keyword
        )
    }

    /// The noun errors name the context by.
    fn subject(&self) -> &'static str {
        match self.names {
            Names::Resource(_) => "capability",
            Names::Grant { .. } => "delegation",
        }
    }

    /// Renders a bare name.
    fn name(&self, name: &str) -> anyhow::Result<Rendered> {
        let cedar_type = match &self.names {
            Names::Resource(class) => match attribute_type(class, name) {
                Some(cedar_type) => (format!("resource.{name}"), cedar_type),
                None => anyhow::bail!(
                    "capability `{}`: `when` condition references `{name}`, \
                     which is not a primitive attribute of `{}`",
                    self.capability,
                    class.name
                ),
            },
            Names::Grant {
                root,
                features,
                model,
                read,
            } => {
                if name == "today" {
                    self.today.set(true);
                    ("context.today".to_string(), CedarType::DateTime)
                } else {
                    let cedar_type = features
                        .iter()
                        .find(|feature| feature.name == name)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "delegation `{}`: `while` condition references `{name}`, \
                                 which is not a feature of the grant record",
                                self.capability
                            )
                        })
                        .and_then(|feature| grant_attribute_type(feature, model))
                        .map_err(|error| {
                            anyhow::anyhow!("delegation `{}`: {error}", self.capability)
                        })?;
                    let mut read = read.borrow_mut();
                    if !read.iter().any(|(seen, _)| seen == name) {
                        read.push((name.to_string(), cedar_type));
                    }
                    (format!("{root}.{name}"), cedar_type)
                }
            }
        };
        let (text, cedar_type) = cedar_type;
        Ok(Rendered {
            text,
            ty: match cedar_type {
                CedarType::Long => Ty::Long { literal: None },
                CedarType::Decimal => Ty::Decimal { literal: None },
                CedarType::DateTime => Ty::DateTime,
                CedarType::String | CedarType::Boolean | CedarType::StringSet => Ty::Other,
            },
        })
    }

    /// `Enum.Literal` inside a `while` condition: the literal's name as a
    /// Cedar string (enum attributes are Cedar `String`s). `None` when the
    /// access is not an enum literal of the model.
    fn enum_literal(&self, receiver: &Expr, member: &str) -> Option<Rendered> {
        let Names::Grant { model, .. } = &self.names else {
            return None;
        };
        let ExprKind::Name(enum_name) = &receiver.kind else {
            return None;
        };
        model
            .packages
            .iter()
            .flat_map(|package| package.enums.iter())
            .find(|candidate| candidate.name == *enum_name)
            .filter(|candidate| candidate.literals.iter().any(|l| l.name == member))
            .map(|_| Rendered::other(cedar_string_literal(member)))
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
            // A `while` condition (pherolang#501) maps dates onto Cedar's
            // `datetime` extension; a resource `when` has no date attributes.
            ExprKind::Date { text, .. } => match self.names {
                Names::Grant { .. } => Ok(Rendered {
                    text: format!("datetime({})", cedar_string_literal(text)),
                    ty: Ty::DateTime,
                }),
                Names::Resource(_) => Err(self.reject("a date literal")),
            },
            ExprKind::Name(name) => self.name(name),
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
                    (UnOp::Neg, Ty::DateTime) => {
                        return Err(self.reject("negation of a date"));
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
                if let Some(literal) = self.enum_literal(receiver, &name.value) {
                    return Ok(literal);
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
        if matches!(lhs.ty, Ty::DateTime) || matches!(rhs.ty, Ty::DateTime) {
            if op.is_arithmetic() {
                return Err(self.reject("date arithmetic"));
            }
            // Cedar overloads the comparison operators for `datetime`.
            return Ok(Rendered::other(format!("({} {op} {})", lhs.text, rhs.text)));
        }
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
            Ty::Other | Ty::DateTime => {
                Err(self.reject("a comparison between a decimal and a non-number"))
            }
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
