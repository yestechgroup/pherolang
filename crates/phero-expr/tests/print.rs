//! The canonical printer ([`phero_expr::print`]): faithful (the parser reads
//! a printed tree back to the same tree, spans aside), minimally
//! parenthesized, and refusing every node with no faithful spelling.

use phero_expr::{parse, print, Expr, ExprKind, Span, Spanned, UnOp};

/// `expr` with every span zeroed, so trees compare by shape alone.
fn strip(expr: &Expr) -> Expr {
    let zero = Span::default();
    let named = |name: &Spanned<String>| Spanned {
        value: name.value.clone(),
        span: zero,
    };
    let kind = match &expr.kind {
        ExprKind::Date { text, .. } => ExprKind::Date {
            text: text.clone(),
            literal_span: zero,
        },
        ExprKind::FeatureAccess {
            receiver,
            name,
            optional_safe,
        } => ExprKind::FeatureAccess {
            receiver: Box::new(strip(receiver)),
            name: named(name),
            optional_safe: *optional_safe,
        },
        ExprKind::Coalesce { value, default } => ExprKind::Coalesce {
            value: Box::new(strip(value)),
            default: Box::new(strip(default)),
        },
        ExprKind::Call {
            receiver,
            name,
            args,
            optional_safe,
        } => ExprKind::Call {
            receiver: Box::new(strip(receiver)),
            name: named(name),
            args: args.iter().map(strip).collect(),
            optional_safe: *optional_safe,
        },
        ExprKind::FunctionCall { name, args } => ExprKind::FunctionCall {
            name: named(name),
            args: args.iter().map(strip).collect(),
        },
        ExprKind::Algebra {
            receiver,
            kind,
            lambda,
            optional_safe,
        } => ExprKind::Algebra {
            receiver: Box::new(strip(receiver)),
            kind: *kind,
            lambda: lambda
                .as_ref()
                .map(|(param, body)| (param.clone(), Box::new(strip(body)))),
            optional_safe: *optional_safe,
        },
        ExprKind::Binary { op, lhs, rhs } => ExprKind::Binary {
            op: *op,
            lhs: Box::new(strip(lhs)),
            rhs: Box::new(strip(rhs)),
        },
        ExprKind::Unary { op, expr } => ExprKind::Unary {
            op: *op,
            expr: Box::new(strip(expr)),
        },
        ExprKind::If { cond, then, else_ } => ExprKind::If {
            cond: Box::new(strip(cond)),
            then: Box::new(strip(then)),
            else_: Box::new(strip(else_)),
        },
        ExprKind::Let { name, init, body } => ExprKind::Let {
            name: named(name),
            init: Box::new(strip(init)),
            body: Box::new(strip(body)),
        },
        ExprKind::Lambda { param, body } => ExprKind::Lambda {
            param: param.clone(),
            body: Box::new(strip(body)),
        },
        ExprKind::ListLiteral(items) => ExprKind::ListLiteral(items.iter().map(strip).collect()),
        other => other.clone(),
    };
    Expr::new(kind, zero)
}

fn tree(source: &str) -> Expr {
    let parsed = parse(source);
    assert!(parsed.errors.is_empty(), "{source}: {:?}", parsed.errors);
    parsed.ast.expect("an expression")
}

/// Every corpus source prints to its expected canonical text, and that text
/// reads back to the same tree.
#[test]
fn printed_trees_read_back_to_the_same_tree() {
    let corpus = [
        ("notional > 0.0", "notional > 0.0"),
        ("a  +  b * c", "a + b * c"),
        ("(a + b) * c", "(a + b) * c"),
        ("a - (b - c)", "a - (b - c)"),
        ("(a - b) - c", "a - b - c"),
        ("a == (b == c)", "a == (b == c)"),
        ("a || b && c", "a || b && c"),
        ("(a || b) && c", "(a || b) && c"),
        ("!a.b", "!a.b"),
        ("(!a).b", "(!a).b"),
        ("-5", "-5"),
        ("a - -5", "a - -5"),
        ("(-5).size()", "(-5).size()"),
        ("x ?: y ?: z", "x ?: y ?: z"),
        ("x ?: (y ?: z)", "x ?: (y ?: z)"),
        ("(x ?: y) + 1", "(x ?: y) + 1"),
        ("if a || b { 1 } else { 2 }", "if (a || b) { 1 } else { 2 }"),
        ("if a { x ?: y } else { z }", "if a { x ?: y } else { z }"),
        (
            "xs.filter(x => x.n > 0).map(x => x.n).sum()",
            "xs.filter(x => x.n > 0).map(x => x.n).sum()",
        ),
        ("xs.first()", "xs.first()"),
        ("xs.first(x => x)", "xs.first(x => x)"),
        (
            "xs.any(x => x == 1) && xs.all(x => x != 2)",
            "xs.any(x => x == 1) && xs.all(x => x != 2)",
        ),
        ("a?.b?.c(1, 2)", "a?.b?.c(1, 2)"),
        ("calc(2.0, [\"leg-1\"])", "calc(2.0, [\"leg-1\"])"),
        ("[]", "[]"),
        ("let a = 1; a + 1", "let a = 1; a + 1"),
        ("(let a = 1; a) + 1", "(let a = 1; a) + 1"),
        ("date(\"2026-01-02\")", "date(\"2026-01-02\")"),
        ("x == null", "x == null"),
        ("\"a\\\"b\\\\c\"", "\"a\\\"b\\\\c\""),
        ("1000.0 + 0.5", "1000.0 + 0.5"),
        ("RateType.FIXED", "RateType.FIXED"),
    ];
    for (source, expected) in corpus {
        let original = tree(source);
        let printed = print(&original).unwrap_or_else(|reason| panic!("{source}: {reason}"));
        assert_eq!(printed, expected, "{source}");
        assert_eq!(
            strip(&tree(&printed)),
            strip(&original),
            "{source} → {printed}"
        );
    }
}

/// Floats print the shortest round-tripping decimal, always with a
/// fractional part and never with an exponent.
#[test]
fn floats_print_canonically() {
    for (value, expected) in [
        (0.0, "0.0"),
        (1.5, "1.5"),
        (1000.0, "1000.0"),
        (0.0000001, "0.0000001"),
        (1e21, "1000000000000000000000.0"),
    ] {
        let printed = print(&Expr::new(ExprKind::Float(value), Span::default())).unwrap();
        assert_eq!(printed, expected);
        let read = tree(&printed);
        assert_eq!(read.kind, ExprKind::Float(value), "{printed}");
    }
}

/// Nodes with no faithful spelling are refused with a reason, never printed
/// lossily.
#[test]
fn unspellable_trees_are_refused() {
    let at = Span::default();
    let leaf = |kind| Expr::new(kind, at);
    let name = |value: &str| Spanned {
        value: value.to_string(),
        span: at,
    };
    let refused = [
        leaf(ExprKind::Int(-1)),
        leaf(ExprKind::Float(f64::INFINITY)),
        leaf(ExprKind::Float(-1.5)),
        leaf(ExprKind::String("two\nlines".to_string())),
        leaf(ExprKind::Name("null".to_string())),
        leaf(ExprKind::Name("has-hyphen".to_string())),
        leaf(ExprKind::FunctionCall {
            name: name("date"),
            args: vec![leaf(ExprKind::String("2026-01-02".to_string()))],
        }),
        leaf(ExprKind::Call {
            receiver: Box::new(leaf(ExprKind::Name("xs".to_string()))),
            name: name("size"),
            args: vec![],
            optional_safe: false,
        }),
        leaf(ExprKind::Lambda {
            param: "x".to_string(),
            body: Box::new(leaf(ExprKind::Name("x".to_string()))),
        }),
    ];
    for expr in refused {
        assert!(print(&expr).is_err(), "{expr:?} printed");
    }
    // The faithful form of a negative literal is the unary minus.
    let negative = leaf(ExprKind::Unary {
        op: UnOp::Neg,
        expr: Box::new(leaf(ExprKind::Int(1))),
    });
    assert_eq!(print(&negative).unwrap(), "-1");
}
