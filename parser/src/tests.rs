use super::*;
use ast::{Calls, ExprId, ExprKind, IfForm};
use syntax::{
    Base, Delimiter, LineColumn, Lint, LintLevel, LintLevels, Literal, NumericIssues, Punct,
    Severity, TokenType,
};

fn shape(parsed: &ParsedExpression<'_>, id: ExprId) -> String {
    shape_in(parsed.ast(), id)
}
fn conditional_shape(ast: &ast::Ast<'_>, id: ExprId) -> String {
    let child = |id| shape_in(ast, id);
    let ExprKind::If {
        form,
        condition,
        then_branch,
        else_branch,
        ..
    } = &ast.get(id).unwrap().kind
    else {
        panic!("expected a conditional")
    };
    let form = match form {
        IfForm::Leading { .. } => "if",
        IfForm::Trailing => "trailing",
    };
    let condition = child(*condition);
    let then_branch = child(*then_branch);
    let else_branch =
        else_branch.map_or_else(String::new, |b| format!(", {}", child(b.expression)));
    format!("{form}({condition}, {then_branch}{else_branch})")
}
const fn arrow_name(calls: Calls) -> &'static str {
    match calls {
        Calls::Many => "arrow",
        Calls::Once => "once",
    }
}
fn marked(unsafety: Option<syntax::Span>, name: &str) -> String {
    format!("{}{name}", unsafety.map_or("", |_| "unsafe "))
}
fn shape_in(ast: &ast::Ast<'_>, id: ExprId) -> String {
    let child = |id| shape_in(ast, id);
    let list = |name: &str, ids: &[ExprId]| {
        let shapes: Vec<_> = ids.iter().map(|id| child(*id)).collect();
        format!("{name}({})", shapes.join(", "))
    };
    match &ast.get(id).unwrap().kind {
        ExprKind::Error => "error".into(),
        ExprKind::Unit { .. } => "unit".into(),
        ExprKind::Block {
            unsafety, marker, ..
        } => marked(*unsafety, marker.map_or("block", |_| "action")),
        ExprKind::Closure {
            parameter, body, ..
        } => {
            format!("closure({}, {})", child(*parameter), child(*body))
        }
        ExprKind::Match { closures, .. } => list("match", closures),
        ExprKind::Discard => "_".into(),
        ExprKind::Typed {
            expression,
            ty,
            default,
            ..
        } => {
            let mut parts = vec![*expression, *ty];
            parts.extend(default.map(|default| default.value));
            list("typed", &parts)
        }
        ExprKind::Arrow {
            unsafety,
            calls,
            parameter,
            result,
            ..
        } => list(
            &marked(*unsafety, arrow_name(*calls)),
            &[*parameter, *result],
        ),
        ExprKind::Named { name, value, .. } => {
            format!("named({}, {})", child(*name), child(*value))
        }
        ExprKind::Compound { op, parts, .. } => list(&format!("{op:?}"), parts),
        ExprKind::Associated { base, member, .. } => {
            format!(
                "associated({}, {})",
                child(*base),
                member.map_or("missing", |m| m.text)
            )
        }
        ExprKind::ForAll { binder, body, .. } => {
            format!("forall({}, {})", child(*binder), child(*body))
        }
        ExprKind::Where {
            base, condition, ..
        } => {
            format!("where({}, {})", child(*base), child(*condition))
        }
        ExprKind::Is { ty, class, .. } => format!("is({}, {})", child(*ty), child(*class)),
        ExprKind::Universe { level } => "$".repeat(*level),
        ExprKind::If { .. } => conditional_shape(ast, id),
        ExprKind::Name(name) => name.text.into(),
        ExprKind::Operator { op, .. } => match op {
            ast::Operator::Binary(op) => format!("op({op:?})"),
            ast::Operator::Comparison(op) => format!("op({op:?})"),
        },
        ExprKind::Literal { text, .. } => (*text).into(),
        ExprKind::Group { expression, .. } => format!("group({})", child(*expression)),
        ExprKind::Unary { op, operand, .. } => format!("{op:?}({})", child(*operand)),
        ExprKind::Binary {
            op, left, right, ..
        } => {
            format!("{op:?}({}, {})", child(*left), child(*right))
        }
        ExprKind::CompareChain { first, links } => {
            let links = links
                .iter()
                .map(|link| format!("{:?} {}", link.op, child(link.next)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("chain({}, {links})", child(*first))
        }
        ExprKind::Tuple { elements, .. } => list("tuple", elements),
        // The parentheses of a single argument are left out.
        ExprKind::Call { callee, argument } => {
            let argument = match ast.get(*argument).unwrap().kind {
                ExprKind::Group { expression, .. } => expression,
                _ => *argument,
            };
            format!("call({}, {})", child(*callee), child(argument))
        }
        ExprKind::Member { base, member, .. } => {
            format!(
                "member({}, {})",
                child(*base),
                member.map_or("missing", |m| m.text)
            )
        }
        ExprKind::Index { base, index, .. } => {
            format!("index({}, {})", child(*base), child(*index))
        }
    }
}
/// The parenthesized node passed by a root call.
fn argument<'a, 'src>(parsed: &'a ParsedExpression<'src>) -> &'a ExprKind<'src> {
    let ExprKind::Call { argument, .. } = parsed.ast().get(parsed.root()).unwrap().kind else {
        panic!("expected a call")
    };
    &parsed.ast().get(argument).unwrap().kind
}
fn root_shape(parsed: &ParsedExpression<'_>) -> String {
    shape(parsed, parsed.root())
}
fn kinds(parsed: &ParsedExpression<'_>) -> Vec<DiagnosticKind> {
    parsed.diagnostics().iter().map(|d| d.kind).collect()
}
fn clean(source: &str, expected: &str) {
    let parsed = parse_expression(source);
    assert_eq!(parsed.diagnostics(), [], "{source}");
    assert_eq!(root_shape(&parsed), expected, "{source}");
    assert_eq!(
        parse_tokens(source, tokenizer::split_tokens(source).collect()).unwrap(),
        parsed
    );
}

#[test]
fn precedence_and_associativity() {
    for (source, expected) in [
        ("-2 ** 2", "Power(-2, 2)"),
        ("- 2 ** 2", "Minus(Power(2, 2))"),
        ("-(2) ** 2", "Minus(Power(group(2), 2))"),
        ("-a ** 2 * b", "Star(Minus(Power(a, 2)), b)"),
        ("+a ** ~b ** !c", "Plus(Power(a, Tilde(Power(b, Not(c)))))"),
        ("2 ** -3 ** 4", "Power(2, Power(-3, 4))"),
        ("2 ** -a * b", "Star(Power(2, Minus(a)), b)"),
        ("a - b - c", "Minus(Minus(a, b), c)"),
        ("&a.b & &c", "And(Borrow(member(a, b)), Borrow(c))"),
        (
            "*a.b * *c ** d",
            "Star(Copy(member(a, b)), Copy(Power(c, d)))",
        ),
        ("a + b * c ** d", "Plus(a, Star(b, Power(c, d)))"),
        ("a + b << c", "Shl(Plus(a, b), c)"),
        ("a >> b % c / d", "Shr(a, Slash(Percent(b, c), d))"),
        (
            "a | b ^ c & d == e < f << g + h * i ** j",
            "Or(a, Caret(b, And(c, chain(d, Eq chain(e, Lt Shl(f, Plus(g, Star(h, Power(i, j)))))))))",
        ),
        ("a || b && c || d", "OrOr(OrOr(a, AndAnd(b, c)), d)"),
        ("a | b && c == d", "AndAnd(Or(a, b), chain(c, Eq d))"),
        ("a ∧ b ∨ c", "OrOr(AndAnd(a, b), c)"),
        ("A × B || c", "Product(A, OrOr(B, c))"),
        ("a >>= f >>= g", "Bind(Bind(a, f), g)"),
        ("a || b >>= c << d", "Bind(OrOr(a, b), Shl(c, d))"),
        ("a >>= b × c", "Product(Bind(a, b), c)"),
        ("a × b >>= c", "Product(a, Bind(b, c))"),
        (
            "a >>= x => b >>= y => c",
            "Bind(a, closure(x, Bind(b, closure(y, c))))",
        ),
        (
            "!~+a.field[0](x)",
            "Not(Tilde(Plus(call(index(member(a, field), 0), x))))",
        ),
    ] {
        clean(source, expected);
    }
}

#[test]
fn comparison_chains_keep_their_tiers() {
    clean("a < b <= c > d >= e", "chain(a, Lt b, Le c, Gt d, Ge e)");
    clean("a == b == c", "chain(a, Eq b, Eq c)");
    clean("a == b != c < d", "chain(a, Eq b, Ne chain(c, Lt d))");
    clean("a < b == c < d", "chain(chain(a, Lt b), Eq chain(c, Lt d))");
    clean("a < (b < c)", "chain(a, Lt group(chain(b, Lt c)))");
}

#[test]
fn calls_members_indices_and_grouping() {
    for (source, expected) in [
        (
            "f(x).field[i](y)",
            "call(index(member(call(f, x), field), i), y)",
        ),
        ("(a + b)(x)", "call(group(Plus(a, b)), x)"),
        ("f()(a, b,)", "call(call(f, unit), tuple(a, b))"),
        ("value.Field", "member(value, Field)"),
        ("pair.0", "member(pair, 0)"),
        ("nested.0.1", "member(member(nested, 0), 1)"),
        (
            "a.12.b.0(x)",
            "call(member(member(member(a, 12), b), 0), x)",
        ),
        ("a.0 + 0.1", "Plus(member(a, 0), 0.1)"),
        ("(1, 2).1", "member(tuple(1, 2), 1)"),
        ("Either::0(5)", "call(associated(Either, 0), 5)"),
        ("A::0.1", "member(associated(A, 0), 1)"),
        (
            "Either::1(n) => n",
            "closure(call(associated(Either, 1), n), n)",
        ),
        ("(a)", "group(a)"),
        ("items[i + 1]", "index(items, Plus(i, 1))"),
        ("不a", "Not(a)"),
    ] {
        clean(source, expected);
    }
}

#[test]
fn leaves_preserve_raw_text_and_lexical_metadata() {
    for source in [
        "0Xff", "1.0e-3", "\"a\\q\"", "'ab'", "badName", "Bad_name", "0b2__",
    ] {
        let parsed = parse_expression(source);
        let root = parsed.ast().get(parsed.root()).unwrap();
        assert_eq!(root.span.byte_start, 0);
        assert_eq!(root.span.byte_end, source.len());
        match &root.kind {
            ExprKind::Name(name) => assert_eq!(name.text, source),
            ExprKind::Literal { text, kind } => {
                assert_eq!(*text, source);
                assert_eq!(TokenType::Literal(*kind), parsed.tokens()[0].token_type);
                assert_eq!(text.as_ptr(), source.as_ptr());
            }
            other => panic!("unexpected leaf: {other:?}"),
        }
        assert_eq!(
            parse_tokens(source, parsed.tokens().to_vec()).unwrap(),
            parsed
        );
    }
    let parsed = parse_expression("0b2__");
    assert_eq!(kinds(&parsed), [DiagnosticKind::Lexical]);
    assert_eq!(
        parsed.diagnostics()[0]
            .details
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>(),
        [
            DetailKind::EmptyDigits,
            DetailKind::InvalidDigit,
            DetailKind::InvalidUnderscore
        ]
    );
}

#[test]
fn source_spans_include_operators_members_and_delimiters() {
    let source = "\t(\"é\"\r\n + a).field[0]";
    let parsed = parse_expression(source);
    assert!(!parsed.has_errors());
    for (_, node) in parsed.ast().iter() {
        let raw = &source[node.span.byte_start..node.span.byte_end];
        match &node.kind {
            ExprKind::Binary { op_span, .. } => {
                assert_eq!(&source[op_span.byte_start..op_span.byte_end], "+");
            }
            ExprKind::Member { dot, member, .. } => {
                assert_eq!(&source[dot.byte_start..dot.byte_end], ".");
                assert_eq!(member.unwrap().text, "field");
            }
            ExprKind::Group { open, close, .. } => {
                assert_eq!(&source[open.byte_start..open.byte_end], "(");
                assert_eq!(close.unwrap().end, LineColumn::new(1, 5));
                assert!(raw.ends_with(')'));
            }
            _ => {}
        }
    }
    assert_eq!(
        parse_tokens(source, parsed.tokens().to_vec()).unwrap(),
        parsed
    );
}

#[test]
fn missing_arguments_and_commas_preserve_later_arguments() {
    for (source, expected, diagnostic) in [
        (
            "f(,x)",
            "call(f, tuple(error, x))",
            DiagnosticKind::ExpectedExpression,
        ),
        (
            "f(a,,b)",
            "call(f, tuple(a, error, b))",
            DiagnosticKind::ExpectedExpression,
        ),
        (
            "f(a b)",
            "call(f, tuple(a, b))",
            DiagnosticKind::MissingComma,
        ),
        (
            "f(a +, b)",
            "call(f, tuple(Plus(a, error), b))",
            DiagnosticKind::ExpectedExpression,
        ),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), expected, "{source}");
        assert_eq!(kinds(&parsed), [diagnostic], "{source}");
    }
    let parsed = parse_expression("f(,x)");
    assert!(
        parsed
            .ast()
            .iter()
            .any(|(_, n)| matches!(n.kind, ExprKind::Error)
                && n.span.byte_start == 2
                && n.span.byte_end == 2)
    );
}

#[test]
fn recovery_preserves_enclosing_closers() {
    let parsed = parse_expression("f(a[b)");
    assert_eq!(root_shape(&parsed), "call(f, index(a, b))");
    let ExprKind::Group {
        expression, close, ..
    } = argument(&parsed)
    else {
        panic!()
    };
    assert!(close.is_some());
    assert!(matches!(
        parsed.ast().get(*expression).unwrap().kind,
        ExprKind::Index { close: None, .. }
    ));
    assert_eq!(
        kinds(&parsed),
        [DiagnosticKind::MismatchedClosing {
            expected: Delimiter::SquareRight,
            found: Delimiter::ParRight
        }]
    );
    assert_eq!(
        parsed.diagnostics()[0].details[0].kind,
        DetailKind::OpeningDelimiter
    );
    for source in ["f(a[b, c)", "f(a[(b), c)"] {
        let parsed = parse_expression(source);
        let ExprKind::Tuple {
            elements, close, ..
        } = argument(&parsed)
        else {
            panic!()
        };
        assert_eq!(elements.len(), 2, "{source}");
        assert!(close.is_some());
    }
}

#[test]
fn commas_make_tuples_wherever_parentheses_appear() {
    for (source, expected) in [
        ("(a, b)", "tuple(a, b)"),
        ("(a, b, c,)", "tuple(a, b, c)"),
        ("((a, b), c)", "tuple(tuple(a, b), c)"),
        ("(a, b) + (c, d)", "Plus(tuple(a, b), tuple(c, d))"),
        ("f((a, b))", "call(f, tuple(a, b))"),
        ("f(())", "call(f, unit)"),
        ("f(a)(b)", "call(call(f, a), b)"),
    ] {
        clean(source, expected);
    }
    for (source, expected, diagnostic) in [
        ("(a,)", "tuple(a)", DiagnosticKind::ExpectedExpression),
        ("(,)", "tuple(error)", DiagnosticKind::ExpectedExpression),
        (
            "(,a)",
            "tuple(error, a)",
            DiagnosticKind::ExpectedExpression,
        ),
        ("(a b)", "tuple(a, b)", DiagnosticKind::MissingComma),
        ("(a = b)", "group(a)", DiagnosticKind::UnexpectedToken),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), expected, "{source}");
        assert_eq!(kinds(&parsed), [diagnostic], "{source}");
    }
}

#[test]
fn arguments_and_indices_touch_what_they_apply_to() {
    for (source, expected) in [
        ("f (a)", "call(f, a)"),
        ("f\n(a, b)", "call(f, tuple(a, b))"),
        ("f(a) (b)", "call(call(f, a), b)"),
        ("f/**/(a)", "call(f, a)"),
        ("items [i]", "index(items, i)"),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), expected, "{source}");
        assert_eq!(
            kinds(&parsed),
            [DiagnosticKind::SpaceBeforeArgument],
            "{source}"
        );
    }
    clean("a + (b)", "Plus(a, group(b))");
    clean(
        "if (a) then (b) else (c)",
        "if(group(a), group(b), group(c))",
    );
    clean("{ a }(b)", "call(block, b)");
    // After a block, a separate parenthesis starts another expression instead.
    let parsed = parse_expression("{ if a then { b } (c) }");
    assert_eq!(parsed.diagnostics(), []);
    let parsed = parse_expression("1 + { a } (b)");
    assert_eq!(root_shape(&parsed), "Plus(1, block)");
    assert_eq!(kinds(&parsed), [DiagnosticKind::TrailingInput]);
}

#[test]
fn extra_index_text_is_not_slice_syntax() {
    for (source, expected) in [
        ("items[i j]", "index(items, i)"),
        ("items[i,j]", "index(items, i)"),
        ("items[i:j]", "index(items, i)"),
        ("items[]", "index(items, error)"),
    ] {
        let parsed = parse_expression(source);
        assert!(parsed.has_errors(), "{source}");
        assert_eq!(root_shape(&parsed), expected, "{source}");
    }
}

#[test]
fn missing_members_and_delimiters_keep_their_structure() {
    for source in ["value.", "value._", "value.if", "value.4_2"] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), "member(value, missing)", "{source}");
        assert_eq!(kinds(&parsed), [DiagnosticKind::ExpectedMember]);
    }
    for source in ["(a", "a[b", "(a]", "a[b}"] {
        let parsed = parse_expression(source);
        assert!(parsed.has_errors());
        assert!(matches!(
            parsed.ast().get(parsed.root()).unwrap().kind,
            ExprKind::Group { close: None, .. } | ExprKind::Index { close: None, .. }
        ));
    }
    for source in ["f(a", "f("] {
        let parsed = parse_expression(source);
        assert_eq!(
            kinds(&parsed),
            [DiagnosticKind::MissingClosing(Delimiter::ParRight)]
        );
        assert!(matches!(
            argument(&parsed),
            ExprKind::Group { close: None, .. } | ExprKind::Unit { close: None, .. }
        ));
    }
}

#[test]
fn unknown_text_reports_lexical_and_syntax_issues() {
    let parsed = parse_expression("é + a");
    assert_eq!(root_shape(&parsed), "Plus(error, a)");
    assert_eq!(
        kinds(&parsed),
        [DiagnosticKind::Lexical, DiagnosticKind::ExpectedExpression]
    );
    assert_eq!(parsed.diagnostics()[0].span.byte_end, 2);
    for source in ["", " ", ")", ","] {
        let parsed = parse_expression(source);
        assert!(parsed.has_errors());
        assert!(matches!(
            parsed.ast().get(parsed.root()).unwrap().kind,
            ExprKind::Error
        ));
    }
}

#[test]
fn misspelled_universe_names_report_each_problem() {
    let parsed = parse_expression("a + $bad_name");
    let lexical = &parsed.diagnostics()[0];
    assert_eq!(lexical.kind, DiagnosticKind::Lexical);
    let details = lexical
        .details
        .iter()
        .map(|detail| (detail.kind, detail.span.byte_start))
        .collect::<Vec<_>>();
    assert_eq!(
        details,
        [
            (DetailKind::LowercaseUniverseName, 5),
            (DetailKind::UnderscoreInProperName, 8),
        ]
    );
}

#[test]
fn unsupported_operators_remain_whole_and_trailing_input_keeps_root() {
    let parsed = parse_expression("++x + y");
    assert_eq!(root_shape(&parsed), "Plus(error, y)");
    assert_eq!(
        kinds(&parsed),
        [DiagnosticKind::UnsupportedOperator(Punct::PlusPlus)]
    );
    let parsed = parse_expression("a := badName /* unfinished");
    assert_eq!(root_shape(&parsed), "a");
    assert_eq!(
        kinds(&parsed),
        [
            DiagnosticKind::TrailingInput,
            DiagnosticKind::Lexical,
            DiagnosticKind::Lexical
        ]
    );
    assert_eq!(parsed.ast().comments().len(), 1);
    assert_eq!(parsed.diagnostics()[0].span.byte_start, 2);
    assert_eq!(
        &parsed.source()
            [parsed.diagnostics()[0].span.byte_start..parsed.diagnostics()[0].span.byte_end],
        ":= badName"
    );
}

#[test]
fn comments_are_retained_in_source_order_but_are_not_operands() {
    let source = "# header\r\na /* middle */ + /// doc\rb # tail";
    let parsed = parse_expression(source);
    assert_eq!(root_shape(&parsed), "Plus(a, b)");
    assert!(!parsed.has_errors());
    assert_eq!(
        parsed
            .ast()
            .comments()
            .iter()
            .map(|c| c.text)
            .collect::<Vec<_>>(),
        ["# header", "/* middle */", "/// doc", "# tail"]
    );
    assert_eq!(
        parse_tokens(source, parsed.tokens().to_vec()).unwrap(),
        parsed
    );
    let parsed = parse_expression("/* unfinished");
    assert_eq!(parsed.ast().comments().len(), 1);
    assert!(kinds(&parsed).contains(&DiagnosticKind::Lexical));
}

fn options(depth: usize, nodes: usize, diagnostics: usize) -> ParseOptions {
    ParseOptions {
        max_depth: NonZeroUsize::new(depth).unwrap(),
        max_nodes: NonZeroUsize::new(nodes).unwrap(),
        max_diagnostics: NonZeroUsize::new(diagnostics).unwrap(),
        lints: LintLevels::default(),
    }
}
#[test]
fn limits_keep_the_comments_and_tokens() {
    for (source, opts, limit) in [
        ("f((a)) # retained", options(1, 100, 10), LimitKind::Depth),
        ("a + b # retained", options(100, 1, 10), LimitKind::Nodes),
    ] {
        let parsed = parse_expression_with_options(source, opts);
        assert!(parsed.ast().get(parsed.root()).is_some());
        assert!(parsed.ast().len() <= opts.max_nodes.get());
        assert_eq!(parsed.ast().comments().len(), 1);
        assert_eq!(
            parsed.tokens(),
            tokenizer::split_tokens(source).collect::<Vec<_>>()
        );
        assert_eq!(kinds(&parsed), [DiagnosticKind::Limit(limit)]);
    }
    let source = "(".repeat(1_000);
    let parsed = parse_expression(&source);
    assert_eq!(kinds(&parsed), [DiagnosticKind::Limit(LimitKind::Depth)]);
    let parsed = parse_expression_with_options("a", options(1, 1, 1));
    assert!(!parsed.has_errors());
}

#[test]
fn the_first_diagnostics_are_kept() {
    let parsed = parse_expression_with_options("é + badName + Bad_name", options(256, 100, 3));
    assert_eq!(
        kinds(&parsed),
        [
            DiagnosticKind::Lexical,
            DiagnosticKind::ExpectedExpression,
            DiagnosticKind::Limit(LimitKind::Diagnostics)
        ]
    );
    assert_eq!(parsed.diagnostics()[2].span.byte_start, 5);
    assert_eq!(root_shape(&parsed), "Plus(Plus(error, badName), Bad_name)");
    let parsed = parse_expression_with_options("é", options(1, 1, 1));
    assert_eq!(
        kinds(&parsed),
        [DiagnosticKind::Limit(LimitKind::Diagnostics)]
    );
}

fn input_error(source: &str, tokens: Vec<Token<'_>>, kind: TokenInputErrorKind) {
    assert_eq!(parse_tokens(source, tokens).unwrap_err().kind, kind);
}
#[test]
fn token_buffer_requires_one_final_eof_and_complete_source_coverage() {
    input_error("", vec![], TokenInputErrorKind::MissingEof);
    let mut tokens: Vec<_> = tokenizer::split_tokens("a b").collect();
    tokens.remove(0);
    input_error("a b", tokens, TokenInputErrorKind::SkippedText);
    let mut tokens: Vec<_> = tokenizer::split_tokens("a").collect();
    tokens.insert(1, tokens[1]);
    input_error("a", tokens, TokenInputErrorKind::UnexpectedEof);
    let mut tokens: Vec<_> = tokenizer::split_tokens("a").collect();
    tokens[0].token_type = TokenType::Eof;
    input_error("a", tokens, TokenInputErrorKind::UnexpectedEof);
    let mut tokens: Vec<_> = tokenizer::split_tokens(" ").collect();
    tokens[0].span = syntax::Span::default();
    input_error(" ", tokens, TokenInputErrorKind::InvalidEof);
}

#[test]
fn token_buffer_rejects_stale_ranges_text_positions_and_issue_offsets() {
    let tokens: Vec<_> = tokenizer::split_tokens("é + a").collect();
    let mut bad = tokens.clone();
    bad[0].span.byte_end = 1;
    input_error("é + a", bad, TokenInputErrorKind::InvalidSpan);
    let mut bad = tokens.clone();
    bad[0].span.byte_end = 100;
    input_error("é + a", bad, TokenInputErrorKind::InvalidSpan);
    let mut bad = tokens.clone();
    bad[0].lexeme = "x";
    input_error("é + a", bad, TokenInputErrorKind::TextMismatch);
    let mut bad = tokens.clone();
    bad[0].span.end.column = 2;
    input_error("é + a", bad, TokenInputErrorKind::PositionMismatch);
    for offset in [1, 3] {
        let mut bad = tokens.clone();
        bad[0].token_type = TokenType::Ident {
            uppercase: Some(offset),
        };
        input_error("é + a", bad, TokenInputErrorKind::InvalidIssueOffset);
    }
    let mut bad = tokens;
    bad[1].span.byte_start = 0;
    input_error("é + a", bad, TokenInputErrorKind::InvalidSpan);
}

#[test]
fn token_buffer_checks_empty_tokens_crlf_and_rebinds_borrowed_text() {
    let mut tokens: Vec<_> = tokenizer::split_tokens("a").collect();
    tokens[0] = Token::new_auto_span(
        TokenType::Ident { uppercase: None },
        "",
        LineColumn::new(0, 0),
        0,
    );
    input_error("a", tokens, TokenInputErrorKind::EmptyToken);
    let tokens = vec![
        Token::new_auto_span(TokenType::Unknown, "\r", LineColumn::new(0, 0), 0),
        Token::new_auto_span(TokenType::Eof, "", LineColumn::new(1, 0), 2),
    ];
    input_error("\r\n", tokens, TokenInputErrorKind::SplitCrLf);
    let source = String::from("a + b");
    let other = source.clone();
    let parsed = parse_tokens(&source, tokenizer::split_tokens(&other).collect()).unwrap();
    assert_eq!(parsed.tokens()[0].lexeme.as_ptr(), source.as_ptr());
    assert_eq!(parsed.source().as_ptr(), source.as_ptr());
}

#[test]
fn token_kinds_are_trusted_without_retokenizing() {
    let source = "1";
    let mut tokens: Vec<_> = tokenizer::split_tokens(source).collect();
    tokens[0].token_type = TokenType::Literal(Literal::Int {
        base: Base::Binary,
        issues: NumericIssues {
            empty_digits: Some(1),
            ..NumericIssues::default()
        },
    });
    let parsed = parse_tokens(source, tokens).unwrap();
    assert_eq!(parsed.diagnostics()[0].details[0].span.byte_start, 1);
    assert_eq!(parsed.diagnostics()[0].details[0].span.byte_end, 1);
}

#[test]
fn issue_positions_handle_offsets_inside_crlf() {
    let source = "\"a\r\nb\"";
    let mut tokens: Vec<_> = tokenizer::split_tokens(source).collect();
    tokens[0].token_type = TokenType::Ident { uppercase: Some(3) };
    let parsed = parse_tokens(source, tokens).unwrap();
    let detail = &parsed.diagnostics()[0].details[0];
    assert_eq!(detail.span.byte_start, 3);
    assert_eq!(detail.span.byte_end, 4);
    assert_eq!(detail.span.start, LineColumn::new(1, 0));
    assert_eq!(detail.span.end, LineColumn::new(1, 0));
}

#[test]
fn synchronization_reports_nested_mismatched_closers() {
    for (source, expected, open, closer, found) in [
        ("(a = {c])", "group(a)", 5, 7, Delimiter::SquareRight),
        (
            "items[a b {c)]",
            "index(items, a)",
            10,
            12,
            Delimiter::ParRight,
        ),
        (
            "f(a = {b], c)",
            "call(f, tuple(a, c))",
            6,
            8,
            Delimiter::SquareRight,
        ),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), expected, "{source}");
        assert_eq!(
            kinds(&parsed),
            [
                DiagnosticKind::UnexpectedToken,
                DiagnosticKind::MismatchedClosing {
                    expected: Delimiter::CurlyRight,
                    found,
                },
            ],
            "{source}"
        );
        let mismatch = &parsed.diagnostics()[1];
        assert_eq!(mismatch.span.byte_start, closer);
        assert_eq!(mismatch.span.byte_end, closer + 1);
        assert_eq!(mismatch.details[0].kind, DetailKind::OpeningDelimiter);
        assert_eq!(mismatch.details[0].span.byte_start, open);
        assert_eq!(mismatch.details[0].span.byte_end, open + 1);
        assert_eq!(
            parse_tokens(source, parsed.tokens().to_vec()).unwrap(),
            parsed
        );
    }
}

#[test]
fn synchronization_unwinds_to_matching_skipped_openers() {
    for (source, mismatches) in [
        ("f(a @ [b(c], d)", 1),
        ("f(a @ [b({c], d)", 2),
        ("f(a @ [b(c)], d)", 0),
        ("f(a @ [b(c{x], d)", 2),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), "call(f, tuple(a, d))", "{source}");
        assert_eq!(
            parsed
                .diagnostics()
                .iter()
                .filter(|d| matches!(d.kind, DiagnosticKind::MismatchedClosing { .. }))
                .count(),
            mismatches,
            "{source}"
        );
        assert_eq!(
            parse_tokens(source, parsed.tokens().to_vec()).unwrap(),
            parsed
        );
    }
}

#[test]
fn synchronization_preserves_closers_owned_by_enclosing_expressions() {
    let source = "f(a[b @ {c), d)";
    let parsed = parse_expression(source);
    assert_eq!(root_shape(&parsed), "call(f, index(a, b))");
    let ExprKind::Group {
        expression, close, ..
    } = argument(&parsed)
    else {
        panic!()
    };
    assert_eq!(close.unwrap().byte_start, 10);
    assert!(matches!(
        parsed.ast().get(*expression).unwrap().kind,
        ExprKind::Index { close: None, .. }
    ));
    assert_eq!(
        kinds(&parsed),
        [
            DiagnosticKind::UnexpectedToken,
            DiagnosticKind::MismatchedClosing {
                expected: Delimiter::SquareRight,
                found: Delimiter::ParRight
            },
            DiagnosticKind::TrailingInput
        ]
    );
}

#[test]
fn long_runs_of_brackets_stop_at_the_diagnostic_limit() {
    let source = format!("f(a @ {}{}, d)", "[".repeat(10_000), "}".repeat(10_000));
    let parsed = parse_expression_with_options(&source, options(2, 5, 3));
    assert_eq!(root_shape(&parsed), "call(f, tuple(a, d))");
    assert_eq!(parsed.diagnostics().len(), 3);
    assert_eq!(
        parsed.diagnostics().last().unwrap().kind,
        DiagnosticKind::Limit(LimitKind::Diagnostics)
    );
    assert_eq!(parsed.tokens().last().unwrap().token_type, TokenType::Eof);
}

#[test]
fn the_builder_and_the_functions_agree() {
    let source = "f(a[b) /* retained */";
    let opts = options(16, 100, 10);
    let expected = parse_expression_with_options(source, opts);
    assert_eq!(
        Parser::new(source)
            .with_options(opts)
            .parse_expression()
            .unwrap(),
        expected
    );
    assert_eq!(
        Parser::from_tokens(source, expected.tokens().to_vec())
            .with_options(opts)
            .parse_expression()
            .unwrap(),
        expected
    );
    let builder = Parser::from_tokens(source, vec![]).with_options(opts);
    assert_eq!(
        builder.parse_expression().unwrap_err().kind,
        TokenInputErrorKind::MissingEof
    );
}

#[test]
fn the_syntax_examples_can_be_parsed() {
    let document = include_str!("../../docs/lite-syntax-examples.md");
    let source = document
        .split("```ogre\n")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    let parsed = parse_file(source);
    assert_eq!(parsed.diagnostics(), [], "{:#?}", parsed.diagnostics());
    assert!(parsed.declarations().len() > 20);
    assert_eq!(Parser::new(source).parse_file().unwrap(), parsed);
    assert_eq!(
        parse_file_tokens(source, parsed.tokens().to_vec()).unwrap(),
        parsed
    );
    assert_eq!(
        Parser::from_tokens(source, parsed.tokens().to_vec())
            .parse_file()
            .unwrap(),
        parsed
    );
}

#[test]
fn closures_take_one_pattern_and_the_rest_of_the_expression() {
    for (source, expected) in [
        ("x => x + 1 | 2", "closure(x, Or(Plus(x, 1), 2))"),
        ("x => y => x + y", "closure(x, closure(y, Plus(x, y)))"),
        ("x => { y => x }", "closure(x, block)"),
        ("T => T", "closure(T, T)"),
        ("() => 42", "closure(unit, 42)"),
        ("_ => 42", "closure(_, 42)"),
        ("(x) => x", "closure(group(x), x)"),
        ("(a, _) => a", "closure(tuple(a, _), a)"),
        ("((a, b), c) => a", "closure(tuple(tuple(a, b), c), a)"),
        ("(x: U3) => x", "closure(group(typed(x, U3)), x)"),
        (
            "(a: U3, (b, _: U1)) => a",
            "closure(tuple(typed(a, U3), tuple(b, typed(_, U1))), a)",
        ),
        ("x => a if x else b", "closure(x, trailing(x, a, b))"),
        ("if a then x => x else b", "if(a, closure(x, x), b)"),
        // A closure can be an operand, since only its body is open-ended.
        ("1 + x => x + 2", "Plus(1, closure(x, Plus(x, 2)))"),
        (
            "f(x => x + 1, 2)",
            "call(f, tuple(closure(x, Plus(x, 1)), 2))",
        ),
        ("(x => x)(1)", "call(group(closure(x, x)), 1)"),
        ("a | b", "Or(a, b)"),
    ] {
        clean(source, expected);
    }
    let source = "x => y";
    let parsed = parse_expression(source);
    let root = parsed.ast().get(parsed.root()).unwrap();
    let ExprKind::Closure { arrow, .. } = root.kind else {
        panic!()
    };
    assert_eq!((arrow.byte_start, arrow.byte_end), (2, 4));
    assert_eq!((root.span.byte_start, root.span.byte_end), (0, 6));
}

#[test]
fn malformed_closures_keep_their_parts() {
    use DiagnosticKind::{
        ExpectedExpression, ExpectedPattern, UnexpectedToken, UnsupportedOperator,
    };
    for (source, expected, diagnostics) in [
        (
            "(-b) => a",
            "closure(group(Minus(b)), a)",
            vec![ExpectedPattern],
        ),
        (
            "(+1) => a",
            "closure(group(Plus(1)), a)",
            vec![ExpectedPattern],
        ),
        ("f(x) => a", "closure(call(f, x), a)", vec![ExpectedPattern]),
        (
            "(a, b + 1) => a",
            "closure(tuple(a, Plus(b, 1)), a)",
            vec![ExpectedPattern],
        ),
        ("x =>", "closure(x, error)", vec![ExpectedExpression]),
        ("=> a", "error", vec![UnsupportedOperator(Punct::FatArrow)]),
        (
            "|x| x",
            "Or(error, x)",
            vec![UnsupportedOperator(Punct::Or)],
        ),
        // These belong in patterns.
        ("_ + 1", "Plus(_, 1)", vec![ExpectedExpression]),
        ("x => _", "closure(x, _)", vec![ExpectedExpression]),
        (
            "f(x: U3, y)",
            "call(f, tuple(typed(x, U3), y))",
            vec![UnexpectedToken],
        ),
        (
            "(x => (y + 1: U3)) + _",
            "Plus(group(closure(x, group(typed(Plus(y, 1), U3)))), _)",
            vec![UnexpectedToken, ExpectedExpression],
        ),
    ] {
        recovers(source, expected, &diagnostics);
    }
}

#[test]
fn a_touching_minus_belongs_to_a_number() {
    for (source, expected) in [
        ("-0x1F", "-0x1F"),
        ("-1.5e-3", "-1.5e-3"),
        ("- 1", "Minus(1)"),
        ("-/**/1", "Minus(1)"),
        ("-\n1", "Minus(1)"),
        ("-a", "Minus(a)"),
        ("+1", "Plus(1)"),
        ("- -1", "Minus(-1)"),
        ("~-1", "Tilde(-1)"),
        ("a-1", "Minus(a, 1)"),
        ("a -1", "Minus(a, 1)"),
        ("a - 1", "Minus(a, 1)"),
        ("a - -1", "Minus(a, -1)"),
        ("1-1", "Minus(1, 1)"),
        ("f(a)-1", "Minus(call(f, a), 1)"),
        ("f(-1)", "call(f, -1)"),
        ("a <-1", "chain(a, Lt -1)"),
    ] {
        clean(source, expected);
    }
}

#[test]
fn literals_are_patterns() {
    for (source, expected) in [
        ("0 => a", "closure(0, a)"),
        ("'x' => a", "closure('x', a)"),
        ("(0, \"s\") => a", "closure(tuple(0, \"s\"), a)"),
        ("-1 => a", "closure(-1, a)"),
        ("- 1 => a", "Minus(closure(1, a))"),
        ("(-1, x) => x", "closure(tuple(-1, x), x)"),
        (
            "Option::some(0) => 1",
            "closure(call(associated(Option, some), 0), 1)",
        ),
        ("-1 + x => x", "Plus(-1, closure(x, x))"),
        ("a - 1 => b", "Minus(a, closure(1, b))"),
    ] {
        clean(source, expected);
    }
}

#[test]
fn match_joins_closures_into_a_function() {
    for (source, expected) in [
        ("match {}", "match()"),
        (
            "match { 0 => 1, n => n }",
            "match(closure(0, 1), closure(n, n))",
        ),
        ("match { _ => { a }, }", "match(closure(_, block))"),
        (
            "match { Option::none() => 0, Option::some(n) => n, }",
            "match(closure(call(associated(Option, none), unit), 0), closure(call(associated(Option, some), n), n))",
        ),
        (
            "match { a => b => a + b }(1)(2)",
            "call(call(match(closure(a, closure(b, Plus(a, b)))), 1), 2)",
        ),
        (
            "x => match { y => x }(x)",
            "closure(x, call(match(closure(y, x)), x))",
        ),
        (
            "f(match { a => b }, c)",
            "call(f, tuple(match(closure(a, b)), c))",
        ),
        (
            "match { a => match { b => c }, d => e }",
            "match(closure(a, match(closure(b, c))), closure(d, e))",
        ),
        (
            "match { a => b if c else d, e => if f then g else h }",
            "match(closure(a, trailing(c, b, d)), closure(e, if(f, g, h)))",
        ),
        (
            "if match { a => b }(c) then d",
            "if(call(match(closure(a, b)), c), d)",
        ),
    ] {
        clean(source, expected);
    }
    let source = "match { a => b, c => d }";
    let parsed = parse_expression(source);
    let root = parsed.ast().get(parsed.root()).unwrap();
    let ExprKind::Match {
        keyword,
        commas,
        open,
        close,
        ..
    } = &root.kind
    else {
        panic!()
    };
    let text = |span: syntax::Span| &source[span.byte_start..span.byte_end];
    assert_eq!(
        [*keyword, commas[0], *open, close.unwrap(), root.span].map(text),
        ["match", ",", "{", "}", source]
    );
}

#[test]
fn malformed_matches_keep_their_closures() {
    use DiagnosticKind::{
        ExpectedClosure, ExpectedExpression, ExpectedMatchBody, ExpectedPattern, MissingClosing,
        MissingComma, UnexpectedToken,
    };
    for (source, expected, diagnostics) in [
        // The value is passed to the function instead.
        (
            "match a { b => c }",
            "match(closure(b, c))",
            vec![ExpectedMatchBody],
        ),
        (
            "match f({ a }) { b => c }",
            "match(closure(b, c))",
            vec![ExpectedMatchBody],
        ),
        ("match", "error", vec![ExpectedMatchBody]),
        ("match a + b", "Plus(error, b)", vec![ExpectedMatchBody]),
        ("(match a, b)", "tuple(error, b)", vec![ExpectedMatchBody]),
        (
            "if match a then { b }",
            "if(error, block)",
            vec![ExpectedMatchBody],
        ),
        ("match { a }", "match(a)", vec![ExpectedClosure]),
        (
            "match { a + 1 => b }",
            "match(Plus(a, closure(1, b)))",
            vec![ExpectedClosure],
        ),
        (
            "match { f(a) => b }",
            "match(closure(call(f, a), b))",
            vec![ExpectedPattern],
        ),
        (
            "match { , a => b }",
            "match(error, closure(a, b))",
            vec![ExpectedExpression],
        ),
        (
            "match { a => b; c => d; }",
            "match(closure(a, b), closure(c, d))",
            vec![MissingComma, MissingComma],
        ),
        (
            "match { a => { b } c => d }",
            "match(closure(a, block), closure(c, d))",
            vec![MissingComma],
        ),
        (
            "match { a => b : c, d => e }",
            "match(closure(a, b), closure(d, e))",
            vec![UnexpectedToken],
        ),
        (
            "match { a => b",
            "match(closure(a, b))",
            vec![MissingClosing(Delimiter::CurlyRight)],
        ),
    ] {
        recovers(source, expected, &diagnostics);
    }
    let parsed = parse_file("const f := match { a => b const g := match { c => d };");
    assert_eq!(parsed.declarations().len(), 2);
}

#[test]
fn let_takes_patterns_and_const_takes_names() {
    for (source, pattern) in [
        ("{ let (a, b) := c; }", "tuple(a, b)"),
        ("{ let (a: U3, _) := c; }", "tuple(typed(a, U3), _)"),
        ("{ let (a, b): Pair(U3, U3) := c; }", "tuple(a, b)"),
        ("{ let _ := c; }", "_"),
        ("@{ let (a, b) <- c; }", "tuple(a, b)"),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(parsed.diagnostics(), [], "{source}");
        let (_, statement) = parsed.ast().statements().next().unwrap();
        let (ast::StmtKind::Let(binding) | ast::StmtKind::Bind(binding)) = &statement.kind else {
            panic!()
        };
        assert_eq!(shape(&parsed, binding.pattern), pattern, "{source}");
    }
    let parsed = parse_expression("{ let f(x) := c; }");
    assert_eq!(kinds(&parsed), [DiagnosticKind::ExpectedPattern]);
    for source in [
        "const (a, b) := c;",
        "const _ := c;",
        "const f(x: U3) := c;",
        "const := c;",
    ] {
        let parsed = parse_file(source);
        assert!(
            kinds_file(&parsed).contains(&DiagnosticKind::ExpectedName),
            "{source}"
        );
        assert_eq!(parsed.declarations().len(), 1);
    }
}

#[test]
fn blocks_preserve_statements_tails_and_missing_semicolons() {
    let source = "{ let x := 1 let y: U3 := 2; { y } let _ := x; ;; y }";
    let parsed = parse_expression(source);
    assert_eq!(kinds(&parsed), [DiagnosticKind::MissingSemicolon]);
    let ExprKind::Block {
        statements,
        tail,
        close,
        ..
    } = &parsed.ast().get(parsed.root()).unwrap().kind
    else {
        panic!()
    };
    assert_eq!(statements.len(), 6);
    assert!(tail.is_some() && close.is_some());
    assert!(
        matches!(parsed.ast().statement(statements[0]).unwrap().kind,ast::StmtKind::Let(ref b) if b.semicolon.is_none())
    );
    assert!(matches!(
        parsed.ast().statement(statements[2]).unwrap().kind,
        ast::StmtKind::Expression {
            semicolon: None,
            ..
        }
    ));
    let parsed = parse_expression("{ { 1 } }");
    assert!(!parsed.has_errors());
    let ExprKind::Block {
        statements, tail, ..
    } = &parsed.ast().get(parsed.root()).unwrap().kind
    else {
        panic!()
    };
    assert!(statements.is_empty() && tail.is_some());
}

#[test]
fn returns_belong_directly_in_action_blocks() {
    use DiagnosticKind::{MissingSemicolon, ReturnOutsideAction};
    for (source, returns, diagnostics) in [
        ("@{ ret 1; }", 1, vec![]),
        ("() => @{ ret; }", 1, vec![]),
        ("@{ if a then @{ ret 1; } else @{ ret 2; } }", 2, vec![]),
        ("{ let f := @{ ret 1; }; f }", 1, vec![]),
        ("@{ ret 1 }", 1, vec![MissingSemicolon]),
        ("{ ret 1; 2 }", 1, vec![ReturnOutsideAction]),
        ("() => { ret 1; }", 1, vec![ReturnOutsideAction]),
        ("@{ { ret 1; } }", 1, vec![ReturnOutsideAction]),
        (
            "@{ let f := () => { ret 1; }; ret 2; }",
            2,
            vec![ReturnOutsideAction],
        ),
        ("@{ @{ a } ret 1; }", 1, vec![]),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(kinds(&parsed), diagnostics, "{source}");
        let count = parsed
            .ast()
            .statements()
            .filter(|(_, s)| matches!(s.kind, ast::StmtKind::Return { .. }))
            .count();
        assert_eq!(count, returns, "{source}");
    }
}

#[test]
fn claims_and_trusted_conditions_are_statements() {
    use DiagnosticKind::{ExpectedExpression, MissingSemicolon};
    for (source, conditions, diagnostics) in [
        ("{ claim a < b; a }", vec!["a < b"], vec![]),
        ("@{ claim a; claim b && c; d }", vec!["a", "b && c"], vec![]),
        ("{ claim a }", vec!["a"], vec![MissingSemicolon]),
        ("{ let x := a claim b; }", vec!["b"], vec![MissingSemicolon]),
        ("{ claim ; a }", vec![""], vec![ExpectedExpression]),
        ("{ trust a < b; a }", vec!["trust a < b"], vec![]),
        (
            "@{ trust a; claim b }",
            vec!["trust a", "b"],
            vec![MissingSemicolon],
        ),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(kinds(&parsed), diagnostics, "{source}");
        let ast = parsed.ast();
        let found: Vec<_> = ast
            .statements()
            .filter_map(|(_, statement)| match statement.kind {
                ast::StmtKind::Claim { condition, .. } => {
                    let span = ast.get(condition).unwrap().span;
                    Some(&source[span.byte_start..span.byte_end])
                }
                ast::StmtKind::Trust {
                    keyword, condition, ..
                } => {
                    let end = ast.get(condition).unwrap().span.byte_end;
                    Some(&source[keyword.byte_start..end])
                }
                _ => None,
            })
            .collect();
        assert_eq!(found, conditions, "{source}");
    }
    assert_ne!(kinds(&parse_expression("(claim a)")), []);
    assert_ne!(kinds(&parse_expression("(trust a)")), []);
}

#[test]
fn statements_after_a_return_are_a_lint() {
    let lint = DiagnosticKind::Lint(Lint::StatementAfterReturn);
    for (source, unreachable) in [
        ("@{ ret 1; a; let b := c; d }", "a; let b := c; d"),
        ("@{ ret 1; ret 2; }", "ret 2;"),
        ("@{ a; ret; ; /* b */ c /* d */ }", "c"),
        ("@{ ret @{ ret 1; a }; }", "a"),
    ] {
        let parsed = parse_expression(source);
        assert_eq!(kinds(&parsed), [lint], "{source}");
        let warning = &parsed.diagnostics()[0];
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(
            &source[warning.span.byte_start..warning.span.byte_end],
            unreachable
        );
        assert!(!parsed.has_errors());
    }
    for source in [
        "@{ ret 1; }",
        "@{ ret 1;; }",
        "@{ if a then @{ ret 1; } b }",
    ] {
        assert_eq!(kinds(&parse_expression(source)), [], "{source}");
    }
    let source = "@{ ret 1; a }";
    let with_level = |level| {
        let lints = LintLevels::default().with(Lint::StatementAfterReturn, level);
        let options = ParseOptions {
            lints,
            ..ParseOptions::default()
        };
        parse_expression_with_options(source, options)
    };
    assert_eq!(with_level(LintLevel::Off).diagnostics(), []);
    let parsed = with_level(LintLevel::Error);
    assert_eq!(kinds(&parsed), [lint]);
    assert!(parsed.has_errors());
}

#[test]
fn omitted_warnings_do_not_count_as_errors() {
    let limit = DiagnosticKind::Limit(LimitKind::Diagnostics);
    for (source, has_errors) in [
        ("@{ @{ ret; a } @{ ret; b } }", false),
        ("@{ @{ ret; a } 1 + }", true),
    ] {
        let parsed = parse_expression_with_options(source, options(256, 100, 1));
        assert_eq!(kinds(&parsed), [limit]);
        assert_eq!(parsed.has_errors(), has_errors, "{source}");
    }
}

#[test]
fn malformed_bindings_and_names_are_retained() {
    let source = "const _bad: U3 := 1; type bad := U3; const _ := 1; const x := v => v; const y := (v: U3) => v;";
    let parsed = parse_file(source);
    assert_eq!(parsed.declarations().len(), 5);
    assert_eq!(
        kinds_file(&parsed),
        [
            DiagnosticKind::ExpectedTypeName,
            DiagnosticKind::ExpectedName,
        ]
    );
    let parsed = parse_expression("{ let x := ; let y: := 2; let z = 3; y }");
    assert!(parsed.has_errors());
    assert_eq!(parsed.ast().statements().len(), 3);
    let (_, statement) = parsed.ast().statements().nth(1).unwrap();
    let ast::StmtKind::Let(binding) = &statement.kind else {
        panic!()
    };
    assert_eq!(shape(&parsed, binding.annotation.unwrap().ty), "error");
}

#[test]
fn const_and_let_name_values_types_and_kinds() {
    let source = "const x := 1; const T := U3; const $K := $ -> $; const F: $K := T => T; type D := U3; type E: $ -> $ := T => T;";
    let parsed = parse_file(source);
    assert_eq!(parsed.diagnostics(), []);
    let declared = parsed
        .declarations()
        .iter()
        .map(|declaration| match declaration {
            ast::Declaration::Const(b) => ("const", shape_in(parsed.ast(), b.pattern)),
            ast::Declaration::Type(b) => ("type", shape_in(parsed.ast(), b.pattern)),
            _ => panic!("unexpected class"),
        })
        .collect::<Vec<_>>();
    let declared: Vec<_> = declared.iter().map(|(k, n)| (*k, n.as_str())).collect();
    assert_eq!(
        declared,
        [
            ("const", "x"),
            ("const", "T"),
            ("const", "$K"),
            ("const", "F"),
            ("type", "D"),
            ("type", "E"),
        ]
    );
    let parsed = parse_expression("{ let T := U3; let $K := $; type E: $ := T; let y: T := 1; y }");
    assert_eq!(parsed.diagnostics(), []);
    // Only types can be declared distinct.
    for source in [
        "type $K := $;",
        "type x := 1;",
        "type _ := U3;",
        "type := U3;",
    ] {
        let kinds = kinds_file(&parse_file(source));
        assert_eq!(kinds, [DiagnosticKind::ExpectedTypeName], "{source}");
    }
    let parsed = parse_file("type A <- U3;");
    assert_eq!(kinds_file(&parsed), [DiagnosticKind::MissingAssignment]);
}
fn kinds_file(parsed: &ParsedFile<'_>) -> Vec<DiagnosticKind> {
    parsed.diagnostics().iter().map(|d| d.kind).collect()
}

#[test]
fn file_recovery_preserves_following_declarations_and_all_comments() {
    for source in [
        "const f: () -> U3 := () => { let x := 1; const next: U3 := 2;",
        "let wrong := 1; const next: U3 := 2;",
        "fun wrong() {} const next: U3 := 2;",
        "const bad: U3 := ; const next: U3 := 2; # tail",
    ] {
        let parsed = parse_file(source);
        assert!(parsed.has_errors(), "{source}");
        let ast::Declaration::Const(last) = parsed.declarations().last().unwrap() else {
            panic!()
        };
        assert!(
            shape_in(parsed.ast(), last.pattern) == "next",
            "{source}: {:?}",
            parsed.declarations()
        );
        assert_eq!(
            parse_file_tokens(source, parsed.tokens().to_vec()).unwrap(),
            parsed
        );
    }
    for source in ["", " # only comment", "/* unfinished"] {
        let parsed = parse_file(source);
        assert_eq!(parsed.declarations(), []);
        assert_eq!(
            parsed.ast().comments().len(),
            usize::from(!source.is_empty())
        );
    }
}

#[test]
fn file_limits_preserve_completed_declarations_and_comments() {
    let source = "const x: U3 := 1; const y: U3 := 2; # retained";
    let parsed = parse_file_with_options(source, options(16, 4, 100));
    assert_eq!(parsed.declarations().len(), 1);
    assert!(kinds_file(&parsed).contains(&DiagnosticKind::Limit(LimitKind::Nodes)));
    assert_eq!(parsed.ast().comments().len(), 1);
    let source = format!(
        "type A := {}U3{}; # retained",
        "(".repeat(1000),
        ")".repeat(1000)
    );
    let parsed = parse_file(&source);
    assert!(kinds_file(&parsed).contains(&DiagnosticKind::Limit(LimitKind::Depth)));
    assert_eq!(parsed.ast().comments().len(), 1);
    assert_eq!(
        Parser::from_tokens("", vec![])
            .parse_file()
            .unwrap_err()
            .kind,
        TokenInputErrorKind::MissingEof
    );
}

#[test]
fn deeply_nested_blocks_and_closures_stop_at_the_default_limit() {
    for source in [
        "{".repeat(1000),
        "() => ".repeat(1000),
        "{ let x := ".repeat(1000),
        "{ ret ".repeat(1000),
        "@{ ret ".repeat(1000),
        "@{ let x <- ".repeat(1000),
        "f(".repeat(1000),
        "if ".repeat(1000),
        "if a then ".repeat(1000),
        "if a then b else ".repeat(1000),
        "a if ".repeat(1000),
        "a if b else ".repeat(1000),
        "∀T. ".repeat(1000),
    ] {
        let parsed = parse_expression_with_options(&source, options(256, 100_000, 1000));
        assert!(kinds(&parsed).contains(&DiagnosticKind::Limit(LimitKind::Depth)));
    }
}

#[test]
fn missing_member_names_preserve_statement_and_declaration_starters() {
    let source = "const x: U3 := a. const y: U3 := 2;";
    let parsed = parse_file(source);
    assert_eq!(parsed.declarations().len(), 2);
    assert_eq!(
        kinds_file(&parsed),
        [
            DiagnosticKind::ExpectedMember,
            DiagnosticKind::MissingSemicolon
        ]
    );
    let parsed = parse_expression("{ let x := a. let y := 2; y }");
    assert_eq!(parsed.ast().statements().len(), 2);
    let parsed = parse_expression("@{ a. ret 2; }");
    assert!(
        parsed
            .ast()
            .statements()
            .any(|(_, s)| matches!(s.kind, ast::StmtKind::Return { .. }))
    );
}

#[test]
fn file_recovery_keeps_types_after_unclosed_blocks_and_respects_junk_nesting() {
    let parsed = parse_file("const f: () -> U3 := () => { let x := 1; type Next := U3;");
    assert_eq!(parsed.declarations().len(), 2);
    assert!(matches!(
        parsed.declarations()[1],
        ast::Declaration::Type(_)
    ));
    let parsed = parse_file("const f: () -> U3 := () => { type Local := U3; 1 }; type Next := U3;");
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    assert_eq!(parsed.declarations().len(), 2);
    assert!(
        parsed
            .ast()
            .statements()
            .any(|(_, s)| matches!(s.kind, ast::StmtKind::Type(_)))
    );
    let parsed = parse_file("{ const hidden: U3 := 1; } const next: U3 := 2;");
    assert_eq!(parsed.declarations().len(), 1);
    let ast::Declaration::Const(binding) = &parsed.declarations()[0] else {
        panic!()
    };
    assert_eq!(shape_in(parsed.ast(), binding.pattern), "next");
}

fn recovers(source: &str, expected: &str, diagnostics: &[DiagnosticKind]) {
    let parsed = parse_expression(source);
    assert_eq!(root_shape(&parsed), expected, "{source}");
    assert_eq!(kinds(&parsed), diagnostics, "{source}");
}
/// Parses a block, returning the shapes of its expression statements and tail.
fn block_shapes(source: &str) -> (Vec<String>, Vec<DiagnosticKind>) {
    let parsed = parse_expression(source);
    let ExprKind::Block {
        statements, tail, ..
    } = &parsed.ast().get(parsed.root()).unwrap().kind
    else {
        panic!("{source}")
    };
    let shapes = statements
        .iter()
        .filter_map(|id| match parsed.ast().statement(*id).unwrap().kind {
            ast::StmtKind::Expression { expression, .. } => Some(expression),
            _ => None,
        })
        .chain(*tail)
        .map(|id| shape(&parsed, id))
        .collect();
    (shapes, kinds(&parsed))
}

#[test]
fn leading_conditionals_take_whole_expressions() {
    for (source, expected) in [
        ("if a then b else c", "if(a, b, c)"),
        ("if a then b", "if(a, b)"),
        ("if a then {} else {}", "if(a, block, block)"),
        (
            "if a < b then a + 1 else b + 1",
            "if(chain(a, Lt b), Plus(a, 1), Plus(b, 1))",
        ),
        ("if a then {} else {} + 1", "if(a, block, Plus(block, 1))"),
        ("if a then f else g(x)", "if(a, f, call(g, x))"),
        ("(if a then b else c) + 1", "Plus(group(if(a, b, c)), 1)"),
        (
            "1 + if a then b else c + 2",
            "Plus(1, if(a, b, Plus(c, 2)))",
        ),
        (
            "if a then b else if c then d else e",
            "if(a, b, if(c, d, e))",
        ),
        ("if a then if b then c else d", "if(a, if(b, c, d))"),
        (
            "if a then if b then c else d else e",
            "if(a, if(b, c, d), e)",
        ),
        ("if if a then b else c then d", "if(if(a, b, c), d)"),
        ("f(if a then b, c)", "call(f, tuple(if(a, b), c))"),
    ] {
        clean(source, expected);
    }
}

#[test]
fn conditional_keywords_and_spans_are_retained() {
    let source = "if a then b else c ";
    let parsed = parse_expression(source);
    let root = parsed.ast().get(parsed.root()).unwrap();
    let ExprKind::If {
        form: IfForm::Leading { then: Some(then) },
        keyword,
        else_branch: Some(branch),
        ..
    } = root.kind
    else {
        panic!()
    };
    let text = |span: syntax::Span| &source[span.byte_start..span.byte_end];
    assert_eq!(
        [keyword, then, branch.keyword, root.span].map(text),
        ["if", "then", "else", "if a then b else c"]
    );
}

#[test]
fn conditionals_ending_in_blocks_may_omit_semicolons() {
    for (source, expected) in [
        (
            "{ if a then {} if b then {} else {} c }",
            vec!["if(a, block)", "if(b, block, block)", "c"],
        ),
        (
            "{ if a then b else if c then {} d }",
            vec!["if(a, b, if(c, block))", "d"],
        ),
        ("{ if a then b; c }", vec!["if(a, b)", "c"]),
        ("{ if a then b }", vec!["if(a, b)"]),
    ] {
        assert_eq!(
            block_shapes(source),
            (expected.iter().map(ToString::to_string).collect(), vec![]),
            "{source}"
        );
    }
    let (shapes, diagnostics) = block_shapes("{ if a then b c }");
    assert_eq!(shapes, ["if(a, b)", "c"]);
    assert_eq!(diagnostics, [DiagnosticKind::MissingSemicolon]);
    let parsed = parse_expression("@{ if a then @{ ret; } b }");
    assert_eq!(parsed.diagnostics(), []);
}

#[test]
fn malformed_conditionals_keep_their_remaining_parts() {
    use DiagnosticKind::{ExpectedExpression, ExpectedMember, MissingThen, UnexpectedToken};
    for (source, expected, diagnostic) in [
        ("if a {} else b", "if(a, block, b)", MissingThen),
        ("if a else b", "if(a, error, b)", MissingThen),
        ("if a", "if(a, error)", MissingThen),
        ("if then b else c", "if(error, b, c)", ExpectedExpression),
        ("if a then else c", "if(a, error, c)", ExpectedExpression),
        ("if a then b else", "if(a, b, error)", ExpectedExpression),
        ("if a + then b", "if(Plus(a, error), b)", ExpectedExpression),
        ("if a. then b", "if(member(a, missing), b)", ExpectedMember),
        ("if a = 3 then b else c", "if(a, b, c)", UnexpectedToken),
        ("if @ a then b", "if(a, b)", DiagnosticKind::ExpectedBlock),
    ] {
        recovers(source, expected, &[diagnostic]);
    }
    for keyword in ["then", "else"] {
        let (shapes, diagnostics) = block_shapes(&format!("{{ a; {keyword} {{ b }} c }}"));
        assert_eq!(shapes, ["a", "block", "c"]);
        assert_eq!(diagnostics, [UnexpectedToken]);
        let (shapes, _) = block_shapes(&format!("{{ a {keyword}; f({keyword}); c }}"));
        assert_eq!(shapes.last().unwrap(), "c");
    }
    let parsed = parse_file("const a: U1 := if b then { c; const d: U1 := if e then f;");
    assert_eq!(parsed.declarations().len(), 2);
}

#[test]
fn trailing_conditionals_bind_more_loosely_than_operators() {
    for (source, expected) in [
        ("a if b else c", "trailing(b, a, c)"),
        ("a if b", "trailing(b, a)"),
        ("{} if a else {}", "trailing(a, block, block)"),
        (
            "a + 1 if b < c else d | e",
            "trailing(chain(b, Lt c), Plus(a, 1), Or(d, e))",
        ),
        ("-a if b", "trailing(b, Minus(a))"),
        (
            "a if b else c if d else e",
            "trailing(b, a, trailing(d, c, e))",
        ),
        ("a if b if c", "trailing(trailing(c, b), a)"),
        (
            "a if b if c else d else e",
            "trailing(trailing(c, b, d), a, e)",
        ),
        ("if a then b if c else d", "if(a, trailing(c, b, d))"),
        (
            "if a then b if c else d else e",
            "if(a, trailing(c, b, d), e)",
        ),
        ("if a then b else c if d", "if(a, b, trailing(d, c))"),
        ("if a if b else c then d", "if(trailing(b, a, c), d)"),
        ("if a if b then c", "if(trailing(b, a), c)"),
        (
            "if a if b if c then d",
            "if(trailing(trailing(c, b), a), d)",
        ),
        ("if {} if a then b", "if(trailing(a, block), b)"),
        ("if if a then b if c then d", "if(if(a, trailing(c, b)), d)"),
        (
            "a if if b if c then d",
            "trailing(if(trailing(c, b), d), a)",
        ),
        (
            "a if if b then c else d else e",
            "trailing(if(b, c, d), a, e)",
        ),
        ("f(a if b, c)", "call(f, tuple(trailing(b, a), c))"),
    ] {
        clean(source, expected);
    }
    let source = " a if b else c ";
    let parsed = parse_expression(source);
    let span = parsed.ast().get(parsed.root()).unwrap().span;
    assert_eq!(&source[span.byte_start..span.byte_end], "a if b else c");
}

#[test]
fn then_decides_whether_if_continues_a_braced_statement() {
    for (source, expected) in [
        ("{ {} if a then b }", vec!["block", "if(a, b)"]),
        ("{ {} if a else b }", vec!["trailing(a, block, b)"]),
        (
            "{ {} if a; if b then c }",
            vec!["trailing(a, block)", "if(b, c)"],
        ),
        (
            "{ if a then {} if b then {} }",
            vec!["if(a, block)", "if(b, block)"],
        ),
        (
            "{ if a then {} if b else {} c }",
            vec!["if(a, trailing(b, block, block))", "c"],
        ),
        (
            "{ {} if a else {} if b then c }",
            vec!["trailing(a, block, block)", "if(b, c)"],
        ),
        (
            "{ {} if if a then b else c then d }",
            vec!["block", "if(if(a, b, c), d)"],
        ),
        (
            "{ {} if if a then b else c }",
            vec!["trailing(if(a, b, c), block)"],
        ),
        (
            "{ {} if a if b else c then d }",
            vec!["block", "if(trailing(b, a, c), d)"],
        ),
        (
            "{ {} if a if b then c }",
            vec!["block", "if(trailing(b, a), c)"],
        ),
        (
            "{ {} if a /* comment */ if b then c }",
            vec!["block", "if(trailing(b, a), c)"],
        ),
        (
            "{ {} if f(x => x) then d }",
            vec!["block", "if(call(f, closure(x, x)), d)"],
        ),
    ] {
        let expected: Vec<_> = expected.iter().map(ToString::to_string).collect();
        assert_eq!(block_shapes(source), (expected, vec![]), "{source}");
    }
    let (shapes, diagnostics) = block_shapes("{ if a {} if b then c }");
    assert_eq!(shapes, ["if(a, block)", "if(b, c)"]);
    assert_eq!(diagnostics, [DiagnosticKind::MissingThen]);
    for (source, expected) in [
        ("{ a if b then c }", ["a", "if(b, c)"]),
        ("{ if a then b if c then d }", ["if(a, b)", "if(c, d)"]),
        ("{ {} if a b }", ["trailing(a, block)", "b"]),
    ] {
        let (shapes, diagnostics) = block_shapes(source);
        assert_eq!(shapes, expected, "{source}");
        assert_eq!(diagnostics, [DiagnosticKind::MissingSemicolon], "{source}");
    }
}

#[test]
fn malformed_trailing_conditionals_keep_their_remaining_parts() {
    for (source, expected, diagnostic) in [
        (
            "a if",
            "trailing(error, a)",
            DiagnosticKind::ExpectedExpression,
        ),
        (
            "a if else b",
            "trailing(error, a, b)",
            DiagnosticKind::ExpectedExpression,
        ),
        (
            "a if b else",
            "trailing(b, a, error)",
            DiagnosticKind::ExpectedExpression,
        ),
        (
            "@ if a else b",
            "trailing(a, error, b)",
            DiagnosticKind::ExpectedBlock,
        ),
        (
            "f(a if b then c)",
            "call(f, tuple(a, if(b, c)))",
            DiagnosticKind::MissingComma,
        ),
    ] {
        recovers(source, expected, &[diagnostic]);
    }
}

#[test]
fn random_conditionals_do_not_break_the_parser() {
    let pieces = [
        "if", "then", "else", "a", "{", "}", "(", ")", ";", ",", "|", "+", ".", "@", "=>", "_",
        ": U3", "->", "$", "∀", "where", "×", "⨿", "::", ":=", "let a", "<-", "ret",
    ];
    let mut state = 1_usize;
    for _ in 0..20_000_u32 {
        let mut source = String::from("() => { ");
        for _ in 0..12_u32 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31_u32);
            source.push_str(pieces[(state >> 16_u32) % pieces.len()]);
            source.push(' ');
        }
        let parsed = parse_expression(&source);
        assert!(parsed.ast().get(parsed.root()).is_some());
        assert!(parse_file(&source).has_errors());
        assert_eq!(
            parse_tokens(&source, parsed.tokens().to_vec()).unwrap(),
            parsed
        );
    }
}

fn declared_shape(ty: &str) -> (String, Vec<DiagnosticKind>) {
    let source = format!("type T := {ty}; const next: U3 := 1;");
    let parsed = parse_file(&source);
    assert_eq!(parsed.declarations().len(), 2, "{source}");
    let ast::Declaration::Type(declared) = &parsed.declarations()[0] else {
        panic!("{source}")
    };
    (
        shape_in(parsed.ast(), declared.initializer),
        kinds_file(&parsed),
    )
}

#[test]
fn types_are_ordinary_expressions() {
    for (source, expected) in [
        ("U3", "U3"),
        ("U(3)", "call(U, 3)"),
        ("U(n + 1)", "call(U, Plus(n, 1))"),
        ("IO(())", "call(IO, unit)"),
        ("Pair(U3)(IO(U1))", "call(call(Pair, U3), call(IO, U1))"),
        ("A -> B -> C", "arrow(A, arrow(B, C))"),
        ("(A -> B) -> C", "arrow(group(arrow(A, B)), C)"),
        ("() -> A", "arrow(unit, A)"),
        ("(A, B)", "tuple(A, B)"),
        ("IO(A) -> IO(B)", "arrow(call(IO, A), call(IO, B))"),
        ("$ -> $$", "arrow($, $$)"),
        ("$Wrapper -> $", "arrow($Wrapper, $)"),
        ("T => T -> T", "closure(T, arrow(T, T))"),
        ("A -> B if c else D", "trailing(c, arrow(A, B), D)"),
        ("A -> T => T", "arrow(A, closure(T, T))"),
    ] {
        assert_eq!(
            declared_shape(source),
            (expected.into(), vec![]),
            "{source}"
        );
        clean(source, expected);
    }
    clean("a < b | c -> d", "arrow(Or(chain(a, Lt b), c), d)");
    clean("A ~> B -> C ~> D", "once(A, arrow(B, once(C, D)))");
    let source = "$Wrapper -> $$";
    let parsed = parse_expression(source);
    let ExprKind::Arrow {
        parameter, arrow, ..
    } = parsed.ast().get(parsed.root()).unwrap().kind
    else {
        panic!()
    };
    assert_eq!((arrow.byte_start, arrow.byte_end), (9, 11));
    assert!(matches!(
        parsed.ast().get(parameter).unwrap().kind,
        ExprKind::Name(ast::Name {
            kind: ast::NameKind::Universe {
                lowercase: None,
                underscore: None
            },
            ..
        })
    ));
}

#[test]
fn quantifiers_and_named_arguments_scope_over_the_rest_of_a_type() {
    for (source, expected) in [
        ("∀T. T -> T", "forall(T, arrow(T, T))"),
        ("forall T. T", "forall(T, T)"),
        ("∀A. ∀B. A -> B", "forall(A, forall(B, arrow(A, B)))"),
        (
            "∀(n: Nat). U(n) -> U(n)",
            "forall(group(typed(n, Nat)), arrow(call(U, n), call(U, n)))",
        ),
        ("(∀T. T) -> A", "arrow(group(forall(T, T)), A)"),
        ("A -> ∀T. T", "arrow(A, forall(T, T))"),
        (
            "(a: A) -> B(a) -> C",
            "arrow(group(typed(a, A)), arrow(call(B, a), C))",
        ),
        ("A -> (b: B) -> C", "arrow(A, arrow(group(typed(b, B)), C))"),
    ] {
        clean(source, expected);
    }
}

#[test]
fn where_constrains_everything_up_to_an_arrow() {
    for (source, expected) in [
        ("A where p", "where(A, p)"),
        ("A where p(1) -> B", "arrow(where(A, call(p, 1)), B)"),
        ("A -> B where p", "arrow(A, where(B, p))"),
        ("A where p where q", "where(where(A, p), q)"),
        (
            "A where n => n > 0 & n < 9",
            "where(A, closure(n, And(chain(n, Gt 0), chain(n, Lt 9))))",
        ),
        (
            "(a: A) -> (b: A) where b <= a -> A",
            "arrow(group(typed(a, A)), arrow(where(group(typed(b, A)), chain(b, Le a)), A))",
        ),
        (
            "(n: A) where n != 0 && p(n)",
            "where(group(typed(n, A)), AndAnd(chain(n, Ne 0), call(p, n)))",
        ),
        (
            "(a: A) × (b: B) where a < b",
            "where(Product(group(typed(a, A)), group(typed(b, B))), chain(a, Lt b))",
        ),
        (
            "A × ((n: B) where p(n))",
            "Product(A, group(where(group(typed(n, B)), call(p, n))))",
        ),
        ("n => A where p", "closure(n, where(A, p))"),
        ("A where p if c else B", "trailing(c, where(A, p), B)"),
    ] {
        clean(source, expected);
    }
}

#[test]
fn quantifiers_take_conditions_that_end_at_a_separated_dot() {
    use DiagnosticKind::{ExpectedExpression, MissingDot};
    for (source, expected) in [
        ("T is Num", "is(T, Num)"),
        ("T is Num && U is Show", "AndAnd(is(T, Num), is(U, Show))"),
        (
            "Pair(T) is Map(U) == a",
            "chain(is(call(Pair, T), call(Map, U)), Eq a)",
        ),
        (
            "∀T where T is Num. T -> T",
            "forall(where(T, is(T, Num)), arrow(T, T))",
        ),
        (
            "∀(n: Nat) where n > 0. U(n)",
            "forall(where(group(typed(n, Nat)), chain(n, Gt 0)), call(U, n))",
        ),
        // A dot that touches the next name reads a member.
        (
            "∀(p: P) where p.x > p.0 && q.\nA",
            "forall(where(group(typed(p, P)), AndAnd(chain(member(p, x), Gt member(p, 0)), q)), A)",
        ),
        (
            "∀T where p(a. b). T",
            "forall(where(T, call(p, member(a, b))), T)",
        ),
        ("∀T where p where q. T", "forall(where(where(T, p), q), T)"),
        (
            "∀T where T is Num. ∀U where p(U). T",
            "forall(where(T, is(T, Num)), forall(where(U, call(p, U)), T))",
        ),
        ("∀T where p. a. b", "forall(where(T, p), member(a, b))"),
        ("∀T where p./* note */T", "forall(where(T, p), T)"),
    ] {
        clean(source, expected);
    }
    for (source, expected, diagnostics) in [
        (
            "∀T where T is Num.T -> T",
            "forall(where(T, is(T, member(Num, T))), error)",
            vec![
                MissingDot,
                DiagnosticKind::UnsupportedOperator(Punct::RArrow),
            ],
        ),
        (
            "∀T where. T",
            "forall(where(T, error), T)",
            vec![ExpectedExpression],
        ),
        (
            "∀T where p",
            "forall(where(T, p), error)",
            vec![MissingDot, ExpectedExpression],
        ),
        ("T is", "is(T, error)", vec![ExpectedExpression]),
        ("is Num", "error", vec![ExpectedExpression]),
    ] {
        recovers(source, expected, &diagnostics);
    }
}

#[test]
fn malformed_quantifiers_and_constraints_keep_their_parts() {
    use DiagnosticKind::{ExpectedExpression, ExpectedName, MissingDot, UnexpectedToken};
    for (source, expected, diagnostics) in [
        ("∀T T", "forall(T, T)", vec![MissingDot]),
        ("∀. T", "forall(error, T)", vec![ExpectedName]),
        ("∀(T). T", "forall(group(T), T)", vec![ExpectedName]),
        ("∀(A, B). A", "forall(tuple(A, B), A)", vec![ExpectedName]),
        ("∀T.", "forall(T, error)", vec![ExpectedExpression]),
        (
            "∀(1: A). A",
            "forall(group(typed(1, A)), A)",
            vec![ExpectedName, UnexpectedToken],
        ),
        ("A where", "where(A, error)", vec![ExpectedExpression]),
        ("where p", "error", vec![ExpectedExpression]),
        // Several names take a product, not a tuple.
        (
            "(a: A, b: B) -> C",
            "arrow(tuple(typed(a, A), typed(b, B)), C)",
            vec![UnexpectedToken, UnexpectedToken],
        ),
    ] {
        recovers(source, expected, &diagnostics);
    }
}

#[test]
fn products_and_coproducts_are_flat() {
    for (source, expected) in [
        ("A × B", "Product(A, B)"),
        ("A >< B >< C", "Product(A, B, C)"),
        ("(A × B) × C", "Product(group(Product(A, B)), C)"),
        ("A ⨿ B <+> C", "Coproduct(A, B, C)"),
        ("A × B ⨿ C × D", "Coproduct(Product(A, B), Product(C, D))"),
        ("A × B -> C", "arrow(Product(A, B), C)"),
        ("A × B where p", "where(Product(A, B), p)"),
        (
            "U(3) × U(n + 1)",
            "Product(call(U, 3), call(U, Plus(n, 1)))",
        ),
        (
            "(x: A) × (y: B)",
            "Product(group(typed(x, A)), group(typed(y, B)))",
        ),
        (
            "(none: Unit) ⨿ (some: T)",
            "Coproduct(group(typed(none, Unit)), group(typed(some, T)))",
        ),
    ] {
        clean(source, expected);
    }
    let source = "A × B × C";
    let parsed = parse_expression(source);
    let ExprKind::Compound { op_spans, .. } = &parsed.ast().get(parsed.root()).unwrap().kind else {
        panic!()
    };
    let symbols: Vec<_> = op_spans
        .iter()
        .map(|span| &source[span.byte_start..span.byte_end])
        .collect();
    assert_eq!(symbols, ["×", "×"]);
}

#[test]
fn products_can_have_one_named_part() {
    use DiagnosticKind::{ExpectedExpression, ExpectedName, UnexpectedToken};
    for (source, expected) in [
        ("(x: A)", "group(typed(x, A))"),
        ("(x := 1)", "group(named(x, 1))"),
        ("A -> (b: B)", "arrow(A, group(typed(b, B)))"),
        ("T => ((==): T)", "closure(T, group(typed(op(Eq), T)))"),
        ("List(x: A)", "call(List, typed(x, A))"),
        // Another pair of parentheses makes the argument a product again.
        ("((x: A)) -> B", "arrow(group(group(typed(x, A))), B)"),
        (
            "Boxed::new(value := x) => x",
            "closure(call(associated(Boxed, new), named(value, x)), x)",
        ),
    ] {
        clean(source, expected);
    }
    for (source, expected, diagnostics) in [
        ("(1: A)", "group(typed(1, A))", vec![UnexpectedToken]),
        (
            "(x: A,)",
            "tuple(typed(x, A))",
            vec![UnexpectedToken, ExpectedExpression],
        ),
        (
            "((+): A) -> B",
            "arrow(group(typed(op(Plus), A)), B)",
            vec![ExpectedName],
        ),
        (
            "((+): A) where p",
            "where(group(typed(op(Plus), A)), p)",
            vec![ExpectedName],
        ),
    ] {
        recovers(source, expected, &diagnostics);
    }
}

#[test]
fn names_belong_to_tuples_types_and_patterns() {
    for (source, expected) in [
        (
            "(x := 1, y := a + b)",
            "tuple(named(x, 1), named(y, Plus(a, b)))",
        ),
        (
            "Point::new(x := 1, y := 2)",
            "call(associated(Point, new), tuple(named(x, 1), named(y, 2)))",
        ),
        ("a.b::c", "associated(member(a, b), c)"),
        (
            "Option(U3)::some(5)",
            "call(associated(call(Option, U3), some), 5)",
        ),
        ("Option::none()", "call(associated(Option, none), unit)"),
        (
            "UserId::new(n) => n",
            "closure(call(associated(UserId, new), n), n)",
        ),
        (
            "Point::new(x := a, y := _) => a",
            "closure(call(associated(Point, new), tuple(named(x, a), named(y, _))), a)",
        ),
        (
            "(Option(T)::some(a: T), b) => a",
            "closure(tuple(call(associated(call(Option, T), some), typed(a, T)), b), a)",
        ),
    ] {
        clean(source, expected);
    }
    let parsed = parse_expression("{ let UserId::new(n) := user; n }");
    assert_eq!(parsed.diagnostics(), []);
}

#[test]
fn malformed_compounds_and_names_keep_their_parts() {
    use DiagnosticKind::{
        ExpectedExpression, ExpectedMember, ExpectedName, ExpectedPattern, UnexpectedToken,
    };
    for (source, expected, diagnostics) in [
        ("A ×", "Product(A, error)", vec![ExpectedExpression]),
        (
            "× A",
            "error",
            vec![DiagnosticKind::UnsupportedOperator(Punct::Product)],
        ),
        ("A::", "associated(A, missing)", vec![ExpectedMember]),
        // Positions are plain decimal numbers without leading zeros.
        ("A::0x1", "associated(A, missing)", vec![ExpectedMember]),
        ("a.01", "member(a, missing)", vec![ExpectedMember]),
        ("a.1_0", "member(a, missing)", vec![ExpectedMember]),
        ("a. 0.1", "member(a, missing)", vec![ExpectedMember]),
        (
            "a.0b",
            "member(a, missing)",
            vec![DiagnosticKind::Lexical, ExpectedMember],
        ),
        ("(1 := 2)", "group(named(1, 2))", vec![ExpectedName]),
        (
            "(x := )",
            "group(named(x, error))",
            vec![ExpectedExpression],
        ),
        (
            "A::b => c",
            "closure(associated(A, b), c)",
            vec![ExpectedPattern],
        ),
        (
            "A.b(c) => c",
            "closure(call(member(A, b), c), c)",
            vec![ExpectedPattern],
        ),
        (
            "(x: A, y: B)",
            "tuple(typed(x, A), typed(y, B))",
            vec![UnexpectedToken, UnexpectedToken],
        ),
    ] {
        recovers(source, expected, &diagnostics);
    }
}

#[test]
fn malformed_types_keep_their_remaining_parts() {
    use DiagnosticKind::{
        ExpectedExpression, ExpectedType, MissingClosing, MissingComma, SpaceBeforeArgument,
        UnsupportedOperator,
    };
    let unclosed = MissingClosing(Delimiter::ParRight);
    for (source, expected, diagnostics) in [
        ("", "error", vec![ExpectedExpression]),
        ("IO (A)", "call(IO, A)", vec![SpaceBeforeArgument]),
        ("Pair(A B)", "call(Pair, tuple(A, B))", vec![MissingComma]),
        ("IO(IO(A)", "call(IO, call(IO, A))", vec![unclosed]),
        ("A ->", "arrow(A, error)", vec![ExpectedExpression]),
        ("-> A", "error", vec![UnsupportedOperator(Punct::RArrow)]),
    ] {
        assert_eq!(
            declared_shape(source),
            (expected.into(), diagnostics),
            "{source}"
        );
    }
    recovers(
        "(a: ) => a",
        "closure(group(typed(a, error)), a)",
        &[ExpectedType],
    );
}

#[test]
fn types_count_toward_limits() {
    let nested = |depth| format!("type T := {}U3{};", "IO(".repeat(depth), ")".repeat(depth));
    // The declaration uses the first level, and the innermost name uses the last.
    let source = nested(254);
    assert!(!parse_file(&source).has_errors());
    for (source, options, limit) in [
        (nested(255), options(256, 1000, 10), LimitKind::Depth),
        (nested(3), options(256, 4, 10), LimitKind::Nodes),
    ] {
        let parsed = parse_file_with_options(&source, options);
        assert_eq!(kinds_file(&parsed), [DiagnosticKind::Limit(limit)]);
    }
    let source = nested(20_000);
    let parsed = parse_file_with_options(&source, options(30_000, 100_000, 10));
    assert!(!parsed.has_errors());
    assert_eq!(parsed.clone(), parsed);
}

#[test]
fn action_blocks_keep_their_marker_and_continue_like_blocks() {
    for (source, expected) in [
        ("@{}", "action"),
        ("@ /* note */ {}", "action"),
        ("@{} if a else @{}", "trailing(a, action, action)"),
        ("if a then @{} else {}", "if(a, action, block)"),
        ("f(@{}, a)", "call(f, tuple(action, a))"),
        ("@{}.run", "member(action, run)"),
    ] {
        clean(source, expected);
    }
    for (source, expected) in [
        (
            "@{ @{} if a then @{} @{} b }",
            vec!["action", "if(a, action)", "action", "b"],
        ),
        (
            "@{ @{} if a else @{} {} b }",
            vec!["trailing(a, action, action)", "block", "b"],
        ),
        ("@{ a; b }", vec!["a", "b"]),
    ] {
        assert_eq!(
            block_shapes(source),
            (expected.iter().map(ToString::to_string).collect(), vec![]),
            "{source}"
        );
    }
    let source = " @{ a } ";
    let parsed = parse_expression(source);
    let root = parsed.ast().get(parsed.root()).unwrap();
    let ExprKind::Block {
        marker: Some(marker),
        ..
    } = root.kind
    else {
        panic!()
    };
    let text = |span: syntax::Span| &source[span.byte_start..span.byte_end];
    assert_eq!([marker, root.span].map(text), ["@", "@{ a }"]);
}

#[test]
fn malformed_action_blocks_keep_their_remaining_parts() {
    use DiagnosticKind::{ExpectedBlock, MissingClosing, MissingComma, MissingThen};
    for (source, expected, diagnostic) in [
        ("@print(a) + b", "Plus(call(print, a), b)", ExpectedBlock),
        ("@if a then b", "if(a, b)", ExpectedBlock),
        ("@", "error", ExpectedBlock),
        ("@ * b", "Star(error, b)", ExpectedBlock),
        ("f(@, a)", "call(f, tuple(error, a))", ExpectedBlock),
        ("if a @{} else b", "if(a, action, b)", MissingThen),
        ("f(a @{})", "call(f, tuple(a, action))", MissingComma),
        ("@{ a", "action", MissingClosing(Delimiter::CurlyRight)),
    ] {
        recovers(source, expected, &[diagnostic]);
    }
    let (shapes, diagnostics) = block_shapes("@{ if a @{} if b then c }");
    assert_eq!(shapes, ["if(a, action)", "if(b, c)"]);
    assert_eq!(diagnostics, [MissingThen]);
}

#[test]
fn unsafe_marks_a_block_or_the_next_arrow() {
    use DiagnosticKind::{ExpectedBlock, ExpectedExpression, MisplacedUnsafe, MissingThen};
    for (source, expected) in [
        ("unsafe A -> B -> C", "unsafe arrow(A, arrow(B, C))"),
        ("A -> unsafe B ~> C", "arrow(A, unsafe once(B, C))"),
        (
            "unsafe A × B -> unsafe C -> D",
            "unsafe arrow(Product(A, B), unsafe arrow(C, D))",
        ),
        (
            "(unsafe A -> B) -> C",
            "arrow(group(unsafe arrow(A, B)), C)",
        ),
        ("∀T. unsafe T -> T", "forall(T, unsafe arrow(T, T))"),
        ("unsafe { a }", "unsafe block"),
        ("unsafe /* why */ @{ a; }", "unsafe action"),
        ("unsafe { a }(b) + c", "Plus(call(unsafe block, b), c)"),
        (
            "if unsafe { a } then unsafe { b } else c",
            "if(unsafe block, unsafe block, c)",
        ),
    ] {
        clean(source, expected);
    }
    for (source, expected, diagnostic) in [
        ("unsafe f(a)", "call(f, a)", MisplacedUnsafe),
        ("unsafe a + b", "Plus(a, b)", MisplacedUnsafe),
        ("unsafe", "error", ExpectedExpression),
        ("unsafe @ a", "a", ExpectedBlock),
        (
            "if a unsafe {} else b",
            "if(a, unsafe block, b)",
            MissingThen,
        ),
    ] {
        recovers(source, expected, &[diagnostic]);
    }
    let source = " unsafe A -> B ";
    let parsed = parse_expression(source);
    let span = parsed.ast().get(parsed.root()).unwrap().span;
    assert_eq!(&source[span.byte_start..span.byte_end], "unsafe A -> B");
}

/// Describes the first `let` statement as its form, assignment text, and value.
fn first_binding(source: &str) -> (String, Vec<DiagnosticKind>) {
    let parsed = parse_expression(source);
    let description = parsed
        .ast()
        .statements()
        .find_map(|(_, statement)| {
            let (form, binding) = match &statement.kind {
                ast::StmtKind::Let(binding) => ("let", binding),
                ast::StmtKind::Bind(binding) => ("bind", binding),
                _ => return None,
            };
            let assignment = binding
                .assignment
                .map_or("missing", |span| &source[span.byte_start..span.byte_end]);
            let value = shape(&parsed, binding.initializer);
            Some(format!("{form} {assignment} {value}"))
        })
        .unwrap();
    (description, kinds(&parsed))
}

#[test]
fn arrows_bind_results_directly_in_action_blocks() {
    use DiagnosticKind::{BindOutsideAction, MissingAssignment, MissingColon};
    for (source, expected, diagnostics) in [
        ("@{ let a <- b; }", "bind <- b", vec![]),
        ("@{ let a<-b; }", "bind <- b", vec![]),
        ("@{ let _ <- f(x); }", "bind <- call(f, x)", vec![]),
        ("@{ let a: IO(U3) <- b; }", "bind <- b", vec![]),
        ("@{ let a: U3 -> $ <- b; }", "bind <- b", vec![]),
        ("@{ let a: U(b <-c) <- b; }", "bind <- b", vec![]),
        ("@{ let a <- @{ b }; }", "bind <- action", vec![]),
        (
            "@{ let a := b <-c; }",
            "let := chain(b, Lt Minus(c))",
            vec![],
        ),
        ("@{ let a U3 <- b; }", "bind <- b", vec![MissingColon]),
        ("@{ let a $ <- b; }", "bind <- b", vec![MissingColon]),
        (
            "@{ let a: <- b; }",
            "bind <- b",
            vec![DiagnosticKind::ExpectedType],
        ),
        ("{ let a <- b; }", "bind <- b", vec![BindOutsideAction]),
        ("@{ { let a <- b; } }", "bind <- b", vec![BindOutsideAction]),
        (
            "@{ () => { let a <- b; } }",
            "bind <- b",
            vec![BindOutsideAction],
        ),
    ] {
        assert_eq!(
            first_binding(source),
            (expected.into(), diagnostics),
            "{source}"
        );
    }
    let (_, diagnostics) = first_binding("@{ let a < - b; }");
    assert_eq!(diagnostics[0], MissingAssignment);
    clean("a <-b", "chain(a, Lt Minus(b))");
    for source in ["const a: U3 <- b;", "type A <- U3;"] {
        assert_eq!(
            kinds_file(&parse_file(source)),
            [MissingAssignment],
            "{source}"
        );
    }
}

#[test]
fn operators_in_parentheses_are_functions() {
    for (source, expected) in [
        ("(+)", "op(Plus)"),
        ("( /* add */ + )", "op(Plus)"),
        ("(-)(a)(b)", "call(call(op(Minus), a), b)"),
        ("fold((*), 1)", "call(fold, tuple(op(Star), 1))"),
        ("(<=)(a)", "call(op(Le), a)"),
        ("(!=)", "op(Ne)"),
        ("(&&)", "op(AndAnd)"),
        ("(>>=)(a)(f)", "call(call(op(Bind), a), f)"),
        ("(-a)", "group(Minus(a))"),
    ] {
        clean(source, expected);
    }
    // Only operators that apply to two values are functions.
    for source in ["(!)", "(->)", "(×)", "(+ +)", "(+"] {
        assert!(parse_expression(source).has_errors(), "{source}");
    }
}

/// Describes the first class or instance as its form, head, and value.
fn first_class(source: &str) -> (String, Vec<DiagnosticKind>) {
    let parsed = parse_file(source);
    let (form, binding) = parsed
        .declarations()
        .iter()
        .find_map(|declaration| match declaration {
            ast::Declaration::Class(binding) => Some(("class", binding)),
            ast::Declaration::Instance(binding) => Some(("instance", binding)),
            _ => None,
        })
        .unwrap();
    let shape = |id| shape_in(parsed.ast(), id);
    (
        format!(
            "{form} {} = {}",
            shape(binding.pattern),
            shape(binding.initializer)
        ),
        kinds_file(&parsed),
    )
}

#[test]
fn classes_and_instances_are_declared_like_other_names() {
    for (source, expected) in [
        (
            "class Num: $ -> $ := T => ((+): T -> T -> T) × (zero: T);",
            "class Num = closure(T, Product(group(typed(op(Plus), arrow(T, arrow(T, T)))), group(typed(zero, T))))",
        ),
        (
            "instance Num(U3 × U3) := ((+) := (a, b) => (c, d) => (a + c, b + d), zero := (0, 0));",
            "instance call(Num, Product(U3, U3)) = tuple(named(op(Plus), closure(tuple(a, b), closure(tuple(c, d), tuple(Plus(a, c), Plus(b, d))))), named(zero, tuple(0, 0)))",
        ),
        (
            "class Eq := T => ((==): T -> T -> Bool);",
            "class Eq = closure(T, group(typed(op(Eq), arrow(T, arrow(T, Bool)))))",
        ),
        (
            "instance Eq(U3) := ((==) := equal);",
            "instance call(Eq, U3) = group(named(op(Eq), equal))",
        ),
        (
            "class Into: $ -> $ -> $ := A => B => (into: A -> B);",
            "class Into = closure(A, closure(B, group(typed(into, arrow(A, B)))))",
        ),
        (
            "instance ∀A where A is Eq. ∀(n: Nat). Eq(Pair(A)(U(n))) := same;",
            "instance forall(where(A, is(A, Eq)), forall(group(typed(n, Nat)), call(Eq, call(call(Pair, A), call(U, n))))) = same",
        ),
        (
            "instance Into(A)(B) := convert;",
            "instance call(call(Into, A), B) = convert",
        ),
    ] {
        assert_eq!(first_class(source), (expected.into(), vec![]), "{source}");
        assert!(parse_expression(source).has_errors());
    }
    let source = "class A := T => (a: T); const x := 1; instance A(U3) := (a := 0); type D := U3;";
    let parsed = parse_file(source);
    assert_eq!(parsed.diagnostics(), []);
    assert_eq!(parsed.declarations().len(), 4);
    let span = parsed.declarations()[0].span();
    assert_eq!(
        &source[span.byte_start..span.byte_end],
        "class A := T => (a: T);"
    );
}

#[test]
fn only_the_parts_of_a_class_can_have_a_default() {
    for (source, expected) in [
        (
            "class A := T => (a: T := b);",
            "class A = closure(T, group(typed(a, T, b)))",
        ),
        (
            "class A: $ -> $ -> $ := S => T => ((a: S) × ((+): T -> T := x => x + 1));",
            "class A = closure(S, closure(T, group(Product(group(typed(a, S)), group(typed(op(Plus), arrow(T, T), closure(x, Plus(x, 1))))))))",
        ),
    ] {
        assert_eq!(first_class(source), (expected.into(), vec![]), "{source}");
    }
    for source in [
        "type A := (a: U8 := 1);",
        "type A := (a: U8 := 1) × (b: U8);",
        "const a: (n: U8 := 1) -> U8 := n => n;",
        "const a := (n: U8 := 1) => n;",
        "class A := T => (a: T) ⨿ (b: T := 1);",
        "class A := T => (a: (b: T := 1) × T);",
        "class A := T => (a: T := (b: T := 1));",
        "class A := T => Box((a: T := 1));",
        "instance A(U8) := (a: U8 := 1);",
    ] {
        let found = kinds_file(&parse_file(source));
        assert!(
            found.contains(&DiagnosticKind::MisplacedDefault),
            "{source}: {found:?}"
        );
    }
}

#[test]
fn an_instance_can_end_after_its_head() {
    let source = "type A := U3; instance ∀T. Eq(Box(T)) ; const x := 1;";
    let parsed = parse_file(source);
    assert_eq!(parsed.diagnostics(), []);
    let [_, ast::Declaration::Inherited(inherited), _] = parsed.declarations() else {
        panic!("{:?}", parsed.declarations());
    };
    assert_eq!(
        shape_in(parsed.ast(), inherited.head),
        "forall(T, call(Eq, call(Box, T)))"
    );
    let span = inherited.span;
    assert_eq!(
        &source[span.byte_start..span.byte_end],
        "instance ∀T. Eq(Box(T)) ;"
    );
    // Its head follows the same rules, and nothing else can end like this.
    for source in ["instance Eq;", "instance eq(T);", "class Eq;", "type A;"] {
        let parsed = parse_file(source);
        assert!(parsed.has_errors(), "{source}");
        assert_eq!(parsed.declarations().len(), 1, "{source}");
    }
}

#[test]
fn malformed_classes_keep_their_parts_and_later_declarations() {
    use DiagnosticKind::{
        ExpectedClassHead, ExpectedExpression, ExpectedName, ExpectedTypeName, MissingAssignment,
        MissingClosing, MissingSemicolon, UnexpectedToken,
    };
    for (source, expected, diagnostics) in [
        ("class num := A;", "class num = A", vec![ExpectedTypeName]),
        (
            "class Num(T) := A;",
            "class call(Num, T) = A",
            vec![ExpectedTypeName],
        ),
        ("class := A;", "class error = A", vec![ExpectedTypeName]),
        ("class Num = A;", "class Num = A", vec![MissingAssignment]),
        (
            "class Num :=;",
            "class Num = error",
            vec![ExpectedExpression],
        ),
        ("class Num := A", "class Num = A", vec![MissingSemicolon]),
        (
            "class Num := T => ((+): T;",
            "class Num = closure(T, group(typed(op(Plus), T)))",
            vec![MissingClosing(Delimiter::ParRight)],
        ),
        (
            "instance Num := a;",
            "instance Num = a",
            vec![ExpectedClassHead],
        ),
        (
            "instance ∀T. T := a;",
            "instance forall(T, T) = a",
            vec![ExpectedClassHead],
        ),
        (
            "instance num(T) := a;",
            "instance call(num, T) = a",
            vec![ExpectedClassHead],
        ),
        (
            "instance := a;",
            "instance error = a",
            vec![ExpectedClassHead],
        ),
        (
            "instance Num(T): A := a;",
            "instance call(Num, T) = a",
            vec![UnexpectedToken],
        ),
        (
            "instance Num(T) := (1 := 2, a := 3);",
            "instance call(Num, T) = tuple(named(1, 2), named(a, 3))",
            vec![ExpectedName],
        ),
    ] {
        let source = format!("{source} const next: U3 := 1;");
        assert_eq!(
            first_class(&source),
            (expected.into(), diagnostics),
            "{source}"
        );
        assert!(matches!(
            parse_file(&source).declarations().last(),
            Some(ast::Declaration::Const(_))
        ));
    }
    let parsed = parse_file("const f := x => { x; class A := B; instance A(U3) := b;");
    assert_eq!(parsed.declarations().len(), 3);
    // The brace form isn't supported, but later declarations survive it.
    let parsed = parse_file("class Num(T) { zero: T; } const next: U3 := 1;");
    assert!(parsed.has_errors());
    assert_eq!(parsed.declarations().len(), 2);
    // Only parts can be named by an operator.
    for source in ["((+): A) -> B", "∀((+): A). B", "((+): A) => b"] {
        assert!(parse_expression(source).has_errors(), "{source}");
    }
}

#[test]
fn random_declarations_do_not_break_the_parser() {
    let pieces = [
        "class", "instance", "Num(T)", "{", "}", "(", ")", "(+)", ":", ":=", ";", "a", "T",
        "const", "type", "let", "match", "=>", "->", ",", "if", "∀", "@", "where", "is", ".", "::",
        "0", "&&", "×",
    ];
    let mut state = 7_usize;
    for _ in 0..20_000_u32 {
        let mut source = String::from("class Num := ");
        for _ in 0..12_u32 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31_u32);
            source.push_str(pieces[(state >> 16_u32) % pieces.len()]);
            source.push(' ');
        }
        let parsed = parse_file(&source);
        assert_ne!(parsed.declarations(), []);
        assert_eq!(
            parse_file_tokens(&source, parsed.tokens().to_vec()).unwrap(),
            parsed
        );
    }
}

#[test]
fn diagnostics_describe_the_problem() {
    let messages = |source| -> Vec<_> {
        parse_file(source)
            .diagnostics()
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(messages("const a := 1"), ["expected `;`"]);
    assert_eq!(messages("const a := (1;"), ["expected `)` to match 1:12"]);
    assert_eq!(
        messages("const a := 0x_;"),
        ["this number has no digits, and an underscore in a number must be between two digits"]
    );
    assert_eq!(
        messages("const a := @{ ret; b; };"),
        ["nothing after `ret` runs"]
    );
}

/// The documentation of each declaration.
fn documentation(source: &str) -> Vec<String> {
    let file = parse_file(source);
    assert!(!file.has_errors(), "{source}: {:?}", file.diagnostics());
    file.documentation()
}

#[test]
fn documentation_belongs_to_the_next_declaration() {
    let source = "/// First.
///   Indented.
# A note.
const a := 1; /// Second,

/// in two parts.
const b := { /// Not this.
    1
};
const c := 1;
/** One line. */ const d := 1;
/// Nothing follows this.";
    let expected = [
        "First.\n  Indented.",
        "Second,\n\nin two parts.",
        "",
        "One line.",
    ];
    assert_eq!(documentation(source), expected);
}

#[test]
fn block_documentation_has_no_margin() {
    let starred = "/**\r\n * One\r\n *\r\n *   two\r\n */ const a := 1;";
    assert_eq!(documentation(starred), ["One\n\n  two"]);
    let plain = "/** Zero\n    One\n\n      two\n*/\nconst a := 1;";
    assert_eq!(documentation(plain), ["Zero\nOne\n\n  two"]);
    let list = "/** Zero\n  * one\n  two\n\u{a0}three */ const a := 1;";
    assert_eq!(documentation(list), ["Zero\n  * one\n  two\n\u{a0}three"]);
    for empty in ["/**/", "/***/", "/** */", "///"] {
        let source = format!("{empty}\nconst a := 1;");
        assert_eq!(documentation(&source), [""], "{empty}");
    }
    let file = parse_file("/** é");
    assert_eq!(file.ast().documentation()[0].markdown(), "é");
}

#[test]
fn examples_are_marked_as_ogre() {
    for (words, expected) in [
        ("", "ogre"),
        ("ogre", "ogre"),
        ("error", "ogre"),
        (" ogre, error", "ogre"),
        ("text", "text"),
        ("ogre text", "ogre text"),
        ("rust,ignore", "rust,ignore"),
    ] {
        let source =
            format!("/// ```{words}\n/// a\n/// ```\n/// b\n/// ````\n/// ```\nconst a := 1;");
        let expected = format!("```{expected}\na\n```\nb\n````ogre\n```\n````");
        assert_eq!(documentation(&source), [expected]);
    }
    let inline = "/// ```a``` is code.\n/// ```\n/// b\n/// ```\nconst a := 1;";
    let expected = "```a``` is code.\n```ogre\nb\n```";
    assert_eq!(documentation(inline), [expected]);
}
