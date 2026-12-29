use super::*;
use ast::{ExprId, ExprKind};
use syntax::{Base, Delimiter, LineColumn, Literal, NumericIssues, Punct, TokenType};

fn shape(parsed: &ParsedExpression<'_>, id: ExprId) -> String {
    let child = |id| shape(parsed, id);
    match &parsed.ast().get(id).unwrap().kind {
        ExprKind::Error => "error".into(),
        ExprKind::Unit { .. } => "unit".into(),
        ExprKind::Block { .. } => "block".into(),
        ExprKind::Lambda { .. } => "lambda".into(),
        ExprKind::Name(name) => name.text.into(),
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
        ExprKind::Call {
            callee, arguments, ..
        } => {
            let args = arguments
                .iter()
                .map(|id| child(*id))
                .collect::<Vec<_>>()
                .join(", ");
            format!("call({}, [{args}])", child(*callee))
        }
        ExprKind::Member { base, member, .. } => {
            format!(
                "member({}, {})",
                child(*base),
                member.map_or("missing", |m| m.name.text)
            )
        }
        ExprKind::Index { base, index, .. } => {
            format!("index({}, {})", child(*base), child(*index))
        }
    }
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
        ("-2 ** 2", "Power(Minus(2), 2)"),
        ("2 ** -3 ** 4", "Power(2, Power(Minus(3), 4))"),
        ("a - b - c", "Minus(Minus(a, b), c)"),
        ("a + b * c ** d", "Plus(a, Star(b, Power(c, d)))"),
        ("a + b << c", "Shl(Plus(a, b), c)"),
        ("a >> b % c / d", "Shr(a, Slash(Percent(b, c), d))"),
        (
            "a | b ^ c & d == e < f << g + h * i ** j",
            "Or(a, Caret(b, And(c, chain(d, Eq chain(e, Lt Shl(f, Plus(g, Star(h, Power(i, j)))))))))",
        ),
        (
            "!~+a.field[0](x)",
            "Not(Tilde(Plus(call(index(member(a, field), 0), [x]))))",
        ),
    ] {
        clean(source, expected);
    }
}

#[test]
fn comparison_chains_keep_their_tiers() {
    clean("a < b <= c > d >= e", "chain(a, Lt b, Le c, Gt d, Ge e)");
    clean("a == b == c", "chain(a, Eq b, Eq c)");
    clean("a < b == c < d", "chain(chain(a, Lt b), Eq chain(c, Lt d))");
    clean("a < (b < c)", "chain(a, Lt group(chain(b, Lt c)))");
}

#[test]
fn calls_members_indices_and_grouping() {
    for (source, expected) in [
        (
            "f(x).field[i](y)",
            "call(index(member(call(f, [x]), field), i), [y])",
        ),
        ("(a + b)(x)", "call(group(Plus(a, b)), [x])"),
        ("f()(a, b,)", "call(call(f, []), [a, b])"),
        ("value.Field", "member(value, Field)"),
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
                assert_eq!(member.unwrap().name.text, "field");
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
            "call(f, [error, x])",
            DiagnosticKind::ExpectedExpression,
        ),
        (
            "f(a,,b)",
            "call(f, [a, error, b])",
            DiagnosticKind::ExpectedExpression,
        ),
        ("f(a b)", "call(f, [a, b])", DiagnosticKind::MissingComma),
        (
            "f(a +, b)",
            "call(f, [Plus(a, error), b])",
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
    assert_eq!(root_shape(&parsed), "call(f, [index(a, b)])");
    let ExprKind::Call {
        arguments, close, ..
    } = &parsed.ast().get(parsed.root()).unwrap().kind
    else {
        panic!()
    };
    assert!(close.is_some());
    assert!(matches!(
        parsed.ast().get(arguments[0]).unwrap().kind,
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
        let ExprKind::Call {
            arguments, close, ..
        } = &parsed.ast().get(parsed.root()).unwrap().kind
        else {
            panic!()
        };
        assert_eq!(arguments.len(), 2, "{source}");
        assert!(close.is_some());
    }
}

#[test]
fn extra_group_and_index_text_is_not_tuple_or_slice_syntax() {
    for (source, expected) in [
        ("(a b)", "group(a)"),
        ("(a,b)", "group(a)"),
        ("items[i j]", "index(items, i)"),
        ("items[i,j]", "index(items, i)"),
        ("items[i:j]", "index(items, i)"),
        ("()", "group(error)"),
        ("items[]", "index(items, error)"),
    ] {
        let parsed = parse_expression(source);
        assert!(parsed.has_errors(), "{source}");
        assert_eq!(root_shape(&parsed), expected, "{source}");
    }
}

#[test]
fn missing_members_and_delimiters_keep_their_structure() {
    for source in ["value.", "value._", "value.if", "value.42"] {
        let parsed = parse_expression(source);
        assert_eq!(root_shape(&parsed), "member(value, missing)", "{source}");
        assert_eq!(kinds(&parsed), [DiagnosticKind::ExpectedMember]);
    }
    for source in ["(a", "f(a", "a[b", "(a]", "a[b}"] {
        let parsed = parse_expression(source);
        assert!(parsed.has_errors());
        assert!(matches!(
            parsed.ast().get(parsed.root()).unwrap().kind,
            ExprKind::Group { close: None, .. }
                | ExprKind::Call { close: None, .. }
                | ExprKind::Index { close: None, .. }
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
    }
}
#[test]
fn depth_and_node_limits_return_a_valid_root_with_all_comments_and_tokens() {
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
fn diagnostic_cap_keeps_earliest_issues_then_reports_truncation() {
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
        ("(a b {c])", "group(a)", 5, 7, Delimiter::SquareRight),
        (
            "items[a b {c)]",
            "index(items, a)",
            10,
            12,
            Delimiter::ParRight,
        ),
        (
            "f(a @ {b], c)",
            "call(f, [a, c])",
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
        assert_eq!(root_shape(&parsed), "call(f, [a, d])", "{source}");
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
    assert_eq!(root_shape(&parsed), "call(f, [index(a, b)])");
    let ExprKind::Call {
        arguments, close, ..
    } = &parsed.ast().get(parsed.root()).unwrap().kind
    else {
        panic!()
    };
    assert_eq!(close.unwrap().byte_start, 10);
    assert!(matches!(
        parsed.ast().get(arguments[0]).unwrap().kind,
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
fn long_delimiter_recovery_respects_the_diagnostic_budget() {
    let source = format!("f(a @ {}{}, d)", "[".repeat(10_000), "}".repeat(10_000));
    let parsed = parse_expression_with_options(&source, options(2, 4, 3));
    assert_eq!(root_shape(&parsed), "call(f, [a, d])");
    assert_eq!(parsed.diagnostics().len(), 3);
    assert_eq!(
        parsed.diagnostics().last().unwrap().kind,
        DiagnosticKind::Limit(LimitKind::Diagnostics)
    );
    assert_eq!(parsed.tokens().last().unwrap().token_type, TokenType::Eof);
}

#[test]
fn consuming_builder_matches_expression_convenience_apis() {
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
