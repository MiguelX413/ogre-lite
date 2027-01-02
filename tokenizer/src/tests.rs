use super::*;

fn tokens(source: &str) -> Vec<Token<'_>> {
    let mut tokens: Vec<_> = split_tokens(source).collect();
    let eof = tokens.pop().unwrap();
    assert_eq!(eof.token_type, TokenType::Eof);
    assert_eq!(eof.lexeme, "");
    assert_eq!(
        (eof.span.byte_start, eof.span.byte_end),
        (source.len(), source.len())
    );
    tokens
}

fn int(base: Base) -> TokenType {
    TokenType::Literal(Literal::Int {
        base,
        issues: NumericIssues::default(),
    })
}

fn float() -> TokenType {
    TokenType::Literal(Literal::Float {
        base: Base::Decimal,
        issues: NumericIssues::default(),
    })
}

#[test]
fn eof_is_emitted_once_at_the_physical_end() {
    for source in ["", " \t\u{b}\u{c}", "\r\n", " \r\n\t\r\n"] {
        let mut iter = split_tokens(source);
        assert_eq!(iter.size_hint().0, 1);
        let eof = iter.next().unwrap();
        assert_eq!(eof.token_type, TokenType::Eof);
        assert_eq!(eof.lexeme, "");
        assert_eq!(
            (eof.span.byte_start, eof.span.byte_end),
            (source.len(), source.len())
        );
        assert_eq!(eof.span.start, eof.span.end);
        assert_eq!(iter.remainder(), "");
        assert_eq!(iter.size_hint(), (0, Some(0)));
        assert_eq!(iter.next(), None);
        assert_eq!(iter.next(), None);
    }
    let eof = split_tokens(" \r\n\t\r\n").next().unwrap();
    assert_eq!(eof.span.start, LineColumn::new(2, 0));
}

#[test]
fn whitespace_is_ascii_only_and_unknown_text_is_grouped() {
    let source = " \t\u{b}\u{c}é\u{a0}☃?foo不β+2";
    let result = tokens(source);
    assert_eq!(
        result.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
        ["é\u{a0}☃?", "foo", "不", "β", "+", "2"]
    );
    assert_eq!(result[0].token_type, TokenType::Unknown);
    assert_eq!(result[2].token_type, TokenType::Punct(Punct::Not));
    assert_eq!(result[3].token_type, TokenType::Unknown);
    assert_eq!(result[0].span.start, LineColumn::new(0, 4));
}

#[test]
fn identifiers_keep_their_kinds_and_spelling_issues() {
    let result = tokens("abc A1 fooBar Bad_name _ _a __ _A 日本語a a不b");
    assert_eq!(
        result.iter().map(|t| t.token_type).collect::<Vec<_>>(),
        [
            TokenType::Ident { uppercase: None },
            TokenType::ProperIdent { underscore: None },
            TokenType::Ident { uppercase: Some(3) },
            TokenType::ProperIdent {
                underscore: Some(3)
            },
            TokenType::Punct(Punct::Underscore),
            TokenType::Ident { uppercase: None },
            TokenType::Ident { uppercase: None },
            TokenType::Ident { uppercase: Some(1) },
            TokenType::Unknown,
            TokenType::Ident { uppercase: None },
            TokenType::Ident { uppercase: None },
            TokenType::Punct(Punct::Not),
            TokenType::Ident { uppercase: None },
        ]
    );
    assert_eq!(result[8].lexeme, "日本語");
    assert_eq!(result[9].lexeme, "a");
}

#[test]
fn keywords_are_exact_and_lowercase() {
    for keyword in [
        Keyword::If,
        Keyword::Then,
        Keyword::Else,
        Keyword::Match,
        Keyword::Let,
        Keyword::Type,
        Keyword::Class,
        Keyword::Ret,
        Keyword::Where,
        Keyword::Is,
        Keyword::Claim,
        Keyword::Trust,
        Keyword::Unsafe,
        Keyword::Cardinality,
        Keyword::Bytes,
        Keyword::Bits,
        Keyword::Const,
        Keyword::Instance,
    ] {
        let source = keyword.to_string();
        let result = tokens(&source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].token_type, TokenType::Keyword(keyword));
    }
    let result = tokens("If ifx fn fun constx miguel kyasig");
    assert_eq!(
        result[0].token_type,
        TokenType::ProperIdent { underscore: None }
    );
    for token in &result[1..] {
        assert_eq!(token.token_type, TokenType::Ident { uppercase: None });
    }
}

#[test]
fn punctuation_preserves_longest_matches() {
    for punct in [
        Punct::Assign,
        Punct::PlusPlus,
        Punct::MinusMinus,
        Punct::Plus,
        Punct::Minus,
        Punct::Star,
        Punct::Slash,
        Punct::StarStar,
        Punct::Percent,
        Punct::Caret,
        Punct::Not,
        Punct::And,
        Punct::Or,
        Punct::AndAnd,
        Punct::OrOr,
        Punct::Bind,
        Punct::Shl,
        Punct::Shr,
        Punct::Eq,
        Punct::EqEq,
        Punct::Gt,
        Punct::Lt,
        Punct::Ge,
        Punct::Le,
        Punct::At,
        Punct::Underscore,
        Punct::Dot,
        Punct::Comma,
        Punct::Semi,
        Punct::Colon,
        Punct::ColonColon,
        Punct::RArrow,
        Punct::TildeArrow,
        Punct::FatArrow,
        Punct::Tilde,
        Punct::ForAll,
        Punct::Exists,
        Punct::PlusPercent,
        Punct::PlusPipe,
        Punct::MinusPipe,
        Punct::MinusPercent,
        Punct::StarPercent,
        Punct::StarPipe,
        Punct::ShlPipe,
        Punct::NotEq,
        Punct::Product,
        Punct::Coproduct,
    ] {
        let source = punct.to_string();
        let result = tokens(&source);
        assert_eq!(result.len(), 1, "{source}");
        assert_eq!(result[0].token_type, TokenType::Punct(punct));
    }
    let result = tokens("--3 ++4 2**3");
    assert_eq!(
        result.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
        ["--", "3", "++", "4", "2", "**", "3"]
    );
}

#[test]
fn unicode_operator_aliases_remain_recognized() {
    for (source, punct) in [
        ("不", Punct::Not),
        ("¬", Punct::Not),
        ("≥", Punct::Ge),
        ("≤", Punct::Le),
        ("≔", Punct::Assign),
        ("≠", Punct::NotEq),
        ("∨", Punct::OrOr),
        ("∧", Punct::AndAnd),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].token_type, TokenType::Punct(punct));
        assert_eq!(result[0].span.byte_end, source.len());
        assert_eq!(result[0].span.end, LineColumn::new(0, 1));
    }
}

#[test]
fn typed_spellings_match_their_symbols() {
    for (source, punct) in [
        ("forall", Punct::ForAll),
        ("><", Punct::Product),
        ("<+>", Punct::Coproduct),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].token_type, TokenType::Punct(punct));
    }
    let lexemes = |source| tokens(source).iter().map(|t| t.lexeme).collect::<Vec<_>>();
    assert_eq!(lexemes("a<+b>c"), ["a", "<", "+", "b", ">", "c"]);
    assert_eq!(lexemes("a><b"), ["a", "><", "b"]);
    assert_eq!(lexemes("a>>=b>>c"), ["a", ">>=", "b", ">>", "c"]);
    assert_eq!(lexemes("!x!=y"), ["!", "x", "!=", "y"]);
    assert_eq!(lexemes("A×B⨿C"), ["A", "×", "B", "⨿", "C"]);
}

#[test]
fn universes_and_their_names_are_distinct_tokens() {
    let named = |lowercase, underscore| TokenType::UniverseIdent {
        lowercase,
        underscore,
    };
    for (source, kind) in [
        ("$", TokenType::Universe),
        ("$$$", TokenType::Universe),
        ("$Wrapper", named(None, None)),
        ("$$Wrapper2", named(None, None)),
        ("$wrapper", named(Some(1), None)),
        ("$$2", named(Some(2), None)),
        ("$Bad_name", named(None, Some(4))),
        ("$_", named(None, Some(1))),
        ("$bad_name", named(Some(1), Some(4))),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1, "{source}");
        assert_eq!(result[0].token_type, kind, "{source}");
    }
    let result = tokens("a$->$ é$");
    assert_eq!(
        result.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
        ["a", "$", "->", "$", "é", "$"]
    );
}

#[test]
fn delimiters_are_separate_tokens() {
    for (source, delimiter) in [
        ("{", Delimiter::CurlyLeft),
        ("}", Delimiter::CurlyRight),
        ("[", Delimiter::SquareLeft),
        ("]", Delimiter::SquareRight),
        ("(", Delimiter::ParLeft),
        (")", Delimiter::ParRight),
    ] {
        assert_eq!(
            tokens(source)[0].token_type,
            TokenType::Delimiter(delimiter)
        );
    }
}

#[test]
fn numbers_keep_raw_lexemes_and_do_not_overflow() {
    for (source, kind) in [
        ("0", int(Base::Decimal)),
        ("000_123", int(Base::Decimal)),
        (
            "99999999999999999999999999999999999999999999999999",
            int(Base::Decimal),
        ),
        ("001_2.030_0", float()),
        (
            "9.99999999999999999999999999999999999999999999999999",
            float(),
        ),
        ("0xDEad_beEF", int(Base::Hexadecimal)),
        ("0XF_f", int(Base::Hexadecimal)),
        (
            "0xffffffffffffffffffffffffffffffffffffffffffffffff",
            int(Base::Hexadecimal),
        ),
        ("0b0010_1101", int(Base::Binary)),
        ("0B1_0", int(Base::Binary)),
        ("0o007_654_321", int(Base::Octal)),
        ("0O7_0", int(Base::Octal)),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1, "{source}");
        assert_eq!(result[0].token_type, kind, "{source}");
        assert_eq!(result[0].lexeme, source);
        assert_eq!(result[0].lexeme.as_ptr(), source.as_ptr());
        assert_eq!(
            result[0].span,
            Span::new((0, 0).into(), (0, source.len()).into(), 0, source.len())
        );
    }
}

#[test]
fn numeric_issues_are_independent_and_recover_at_the_next_token() {
    for (body, base, issues) in [
        (
            "0b",
            Base::Binary,
            NumericIssues {
                empty_digits: Some(2),
                ..NumericIssues::default()
            },
        ),
        (
            "0O___",
            Base::Octal,
            NumericIssues {
                empty_digits: Some(5),
                invalid_underscore: Some(2),
                ..NumericIssues::default()
            },
        ),
        (
            "0b2",
            Base::Binary,
            NumericIssues {
                empty_digits: Some(3),
                invalid_digit: Some(2),
                ..NumericIssues::default()
            },
        ),
        (
            "0bfoo",
            Base::Binary,
            NumericIssues {
                empty_digits: Some(5),
                invalid_digit: Some(2),
                ..NumericIssues::default()
            },
        ),
        (
            "0b102foo",
            Base::Binary,
            NumericIssues {
                invalid_digit: Some(4),
                ..NumericIssues::default()
            },
        ),
        (
            "0xG",
            Base::Hexadecimal,
            NumericIssues {
                empty_digits: Some(3),
                invalid_digit: Some(2),
                ..NumericIssues::default()
            },
        ),
        (
            "0B1__2",
            Base::Binary,
            NumericIssues {
                invalid_digit: Some(5),
                invalid_underscore: Some(3),
                ..NumericIssues::default()
            },
        ),
        (
            "42u32",
            Base::Decimal,
            NumericIssues {
                invalid_digit: Some(2),
                ..NumericIssues::default()
            },
        ),
    ] {
        let source = format!("{body}+2");
        let result = tokens(&source);
        assert_eq!(result.len(), 3, "{body}");
        assert_eq!(
            result[0].token_type,
            TokenType::Literal(Literal::Int { base, issues }),
            "{body}"
        );
        assert_eq!(result[0].lexeme, body);
        assert_eq!(result[1].token_type, TokenType::Punct(Punct::Plus));
        assert_eq!(result[1].span.byte_start, body.len());
        assert_eq!(result[2].token_type, int(Base::Decimal));
    }
}

#[test]
fn malformed_underscores_retain_the_first_offset() {
    for (source, offset, base, is_float) in [
        ("1_", 1, Base::Decimal, false),
        ("1__", 1, Base::Decimal, false),
        ("1_.2", 1, Base::Decimal, true),
        ("1._2", 2, Base::Decimal, true),
        ("1.__2", 2, Base::Decimal, true),
        ("1.2_", 3, Base::Decimal, true),
        ("1_2.3__", 5, Base::Decimal, true),
        ("0x_FF", 2, Base::Hexadecimal, false),
        ("0XFF_", 4, Base::Hexadecimal, false),
        ("0B1___0", 3, Base::Binary, false),
        ("0o7__0", 3, Base::Octal, false),
    ] {
        let issues = NumericIssues {
            invalid_underscore: Some(offset),
            ..NumericIssues::default()
        };
        let literal = if is_float {
            Literal::Float { base, issues }
        } else {
            Literal::Int { base, issues }
        };
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].token_type,
            TokenType::Literal(literal),
            "{source}"
        );
        assert_eq!(result[0].lexeme, source);
    }
}

#[test]
fn numeric_boundaries_preserve_signs_points_and_identifiers() {
    for (source, expected) in [
        ("a-1+2", vec!["a", "-", "1", "+", "2"]),
        ("1+-2", vec!["1", "+", "-", "2"]),
        ("-0xFF+0B10", vec!["-", "0xFF", "+", "0B10"]),
        ("123.count_ones", vec!["123", ".", "count_ones"]),
        ("1._field", vec!["1", ".", "_field"]),
        (".5 1. 1..2", vec![".", "5", "1", ".", "1", ".", ".", "2"]),
        ("1.25.3", vec!["1.25", ".", "3"]),
        (
            "a.0.1::2.3",
            vec!["a", ".", "0", ".", "1", "::", "2", ".", "3"],
        ),
        ("a.0 .1.2e3", vec!["a", ".", "0", ".", "1", ".", "2e3"]),
        ("a. 0.1", vec!["a", ".", "0.1"]),
        ("12é 0b١", vec!["12", "é", "0b", "١"]),
        (
            "0xFF.foo 0b1不0o7",
            vec!["0xFF", ".", "foo", "0b1", "不", "0o7"],
        ),
    ] {
        let result = tokens(source);
        assert_eq!(
            result.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn quoted_literals_remain_raw_without_escape_or_length_validation() {
    let source = r#""a\n\"b\\c\q" '\n' '\'' '\\' '\q' '' 'ab' "é""#;
    let expected = [
        r#""a\n\"b\\c\q""#,
        r"'\n'",
        r"'\''",
        r"'\\'",
        r"'\q'",
        "''",
        "'ab'",
        "\"é\"",
    ];
    let result = tokens(source);
    assert_eq!(result.len(), expected.len());
    for (token, lexeme) in result.iter().zip(expected) {
        assert_eq!(token.lexeme, lexeme);
        let literal = if lexeme.starts_with('"') {
            Literal::String { unterminated: None }
        } else {
            Literal::Character {
                unterminated: None,
                line_break: None,
            }
        };
        assert_eq!(token.token_type, TokenType::Literal(literal));
        assert_eq!(
            token.lexeme.as_ptr(),
            source[token.span.byte_start..token.span.byte_end].as_ptr()
        );
    }
}

#[test]
fn escaped_delimiters_and_backslashes_preserve_boundaries() {
    for (source, lexeme) in [
        (r#""a\\" tail"#, r#""a\\""#),
        (r#""a\"b" tail"#, r#""a\"b""#),
        (r"'\\' tail", r"'\\'"),
        (r"'\'' tail", r"'\''"),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].lexeme, lexeme);
        assert_eq!(result[1].lexeme, "tail");
    }
}

#[test]
fn unterminated_quotes_are_flagged_before_eof() {
    for source in [
        "\"unfinished",
        "\"trailing\\",
        r#""escaped\""#,
        "'unfinished",
        "'trailing\\",
        r"'escaped\'",
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].lexeme, source);
        let literal = if source.starts_with('"') {
            Literal::String {
                unterminated: Some(source.len()),
            }
        } else {
            Literal::Character {
                unterminated: Some(source.len()),
                line_break: None,
            }
        };
        assert_eq!(result[0].token_type, TokenType::Literal(literal));
    }
}

#[test]
fn character_literals_stop_before_even_escaped_line_breaks() {
    for ending in ["\n", "\r\n", "\r"] {
        for prefix in ["'a", "'a\\"] {
            let source = format!("{prefix}{ending}next");
            let result = tokens(&source);
            assert_eq!(result.len(), 2);
            assert_eq!(result[0].lexeme, prefix);
            assert_eq!(
                result[0].token_type,
                TokenType::Literal(Literal::Character {
                    unterminated: Some(prefix.len()),
                    line_break: Some(prefix.len()),
                })
            );
            assert_eq!(result[1].lexeme, "next");
            assert_eq!(result[1].span.start, LineColumn::new(1, 0));
            assert_eq!(result[1].span.byte_start, prefix.len() + ending.len());
        }
    }
}

#[test]
fn multiline_strings_preserve_crlf_and_unicode_spans() {
    let source = "\"é\r\nβ\ré\n字\"";
    let result = tokens(source);
    assert_eq!(result.len(), 1);
    assert_eq!(
        result[0].token_type,
        TokenType::Literal(Literal::String { unterminated: None })
    );
    assert_eq!(result[0].lexeme, source);
    assert_eq!(
        result[0].span,
        Span::new((0, 0).into(), (3, 2).into(), 0, 15)
    );
}

#[test]
fn line_comments_preserve_markers_spaces_and_line_boundaries() {
    for ending in ["\n", "\r\n", "\r"] {
        for (prefix, doc) in [
            ("// text  ", false),
            ("/// text  ", true),
            ("////", true),
            ("//!", false),
        ] {
            let source = format!("{prefix}{ending}next");
            let result = tokens(&source);
            assert_eq!(result.len(), 2);
            assert_eq!(
                result[0].token_type,
                TokenType::Comment(Comment::Line { doc })
            );
            assert_eq!(result[0].lexeme, prefix);
            assert_eq!(result[1].lexeme, "next");
            assert_eq!(result[1].span.start, LineColumn::new(1, 0));
            assert_eq!(result[1].span.byte_start, prefix.len() + ending.len());
        }
    }
}

#[test]
fn spans_track_byte_ranges_and_all_line_endings() {
    let source = " \tα\r\nbeta\rgamma\n+0";
    let result = tokens(source);
    let expected = [
        ("α", (0, 2), (0, 3), 2, 4),
        ("beta", (1, 0), (1, 4), 6, 10),
        ("gamma", (2, 0), (2, 5), 11, 16),
        ("+", (3, 0), (3, 1), 17, 18),
        ("0", (3, 1), (3, 2), 18, 19),
    ];
    assert_eq!(result.len(), expected.len());
    for (token, (lexeme, start, end, byte_start, byte_end)) in result.iter().zip(expected) {
        assert_eq!(token.lexeme, lexeme);
        assert_eq!(
            token.span,
            Span::new(start.into(), end.into(), byte_start, byte_end)
        );
        assert_eq!(token.lexeme.as_ptr(), source[byte_start..byte_end].as_ptr());
    }
}

#[test]
fn iterator_accessors_and_size_hints_include_eof() {
    for source in ["", "  ", "a+2\n", "é☃x", "0b2", "\"unfinished"] {
        let mut iter = split_tokens(source);
        assert_eq!(iter.original(), source);
        assert_eq!(iter.remainder(), source);
        loop {
            let (min, max) = iter.size_hint();
            let count = iter.clone().count();
            assert!(min <= count);
            assert!(max.is_none_or(|max| count <= max));
            let Some(token) = iter.next() else {
                break;
            };
            assert_eq!(iter.line_column(), token.span.end);
            assert_eq!(iter.remainder(), &source[token.span.byte_end..]);
        }
        assert_eq!(iter.next(), None);
    }
}

#[test]
fn escapes_are_decoded_only_by_the_separate_helper() {
    assert!(matches!(parse_escapes("plain"), Ok(Cow::Borrowed("plain"))));
    assert_eq!(parse_escapes(r#"\n\t\0\\\"\'"#).unwrap(), "\n\t\0\\\"'");
    assert_eq!(parse_escapes("a\\\nb").unwrap(), "ab");
    assert_eq!(parse_escapes("trailing\\"), Err(ParseEscapesError('\\')));
    assert_eq!(parse_escapes(r"\x"), Err(ParseEscapesError('x')));
    assert_eq!(
        parse_escapes(r"\x").unwrap_err().to_string(),
        "Invalid escape \\x"
    );
}

#[test]
fn every_lexeme_borrows_the_original_source() {
    let source = String::from("fooBar Bad_name 0b2 1__2.3_ 不 é☃ \"\\q\" 'ab' // hi\r\n");
    for token in split_tokens(&source) {
        let slice = &source[token.span.byte_start..token.span.byte_end];
        assert_eq!(token.lexeme, slice);
        assert_eq!(token.lexeme.as_ptr(), slice.as_ptr());
    }
}

#[test]
fn decimal_exponents_preserve_their_raw_lexemes() {
    for source in [
        "1e6",
        "1E+6",
        "1.5E-3",
        "1_000.2_5e1_0",
        "0e0",
        "1e000",
        "1e99999999999999999999999999999999999999999999999999",
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].token_type, float(), "{source}");
        assert_eq!(result[0].lexeme, source);
        assert_eq!(result[0].lexeme.as_ptr(), source.as_ptr());
    }
}

#[test]
fn exponent_signs_belong_to_literals_but_leading_signs_do_not() {
    let result = tokens("-1e-3+2E+4");
    assert_eq!(
        result.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
        ["-", "1e-3", "+", "2E+4"]
    );
    assert_eq!(result[0].token_type, TokenType::Punct(Punct::Minus));
    assert_eq!(result[1].token_type, float());
    assert_eq!(
        result[1].span,
        Span::new((0, 1).into(), (0, 5).into(), 1, 5)
    );
    assert_eq!(result[2].token_type, TokenType::Punct(Punct::Plus));
    assert_eq!(result[3].token_type, float());
    assert_eq!(
        result[3].span,
        Span::new((0, 6).into(), (0, 10).into(), 6, 10)
    );
}

#[test]
fn exponent_issues_are_independent_and_use_source_byte_offsets() {
    for (source, empty_exponent, invalid_digit, invalid_underscore) in [
        ("1e", Some(2), None, None),
        ("1e+", Some(3), None, None),
        ("1e-", Some(3), None, None),
        ("1efoo", Some(5), Some(2), None),
        ("1e2foo", None, Some(3), None),
        ("1efoo2", None, Some(2), None),
        ("1_e3", None, None, Some(1)),
        ("1e_3", None, None, Some(2)),
        ("1e+_3", None, None, Some(3)),
        ("1e3_", None, None, Some(3)),
        ("1e3__0", None, None, Some(3)),
        ("1_e+__foo", Some(9), Some(6), Some(1)),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].lexeme, source);
        assert_eq!(
            result[0].token_type,
            TokenType::Literal(Literal::Float {
                base: Base::Decimal,
                issues: NumericIssues {
                    empty_exponent,
                    invalid_digit,
                    invalid_underscore,
                    ..NumericIssues::default()
                },
            }),
            "{source}"
        );
    }
}

#[test]
fn exponent_recovery_preserves_following_operators_and_delimiters() {
    for (source, expected) in [
        ("1e++2", vec!["1e+", "+", "2"]),
        ("1e--2", vec!["1e-", "-", "2"]),
        ("1e+-2", vec!["1e+", "-", "2"]),
        ("1e+;next", vec!["1e+", ";", "next"]),
        ("1e2.3", vec!["1e2", ".", "3"]),
        ("1.e3", vec!["1", ".", "e3"]),
        ("1e3é", vec!["1e3", "é"]),
        ("0x1e+2", vec!["0x1e", "+", "2"]),
        ("0b1e-2", vec!["0b1e", "-", "2"]),
    ] {
        let result = tokens(source);
        assert_eq!(
            result.iter().map(|t| t.lexeme).collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
    let result = tokens("1e++2");
    assert_eq!(
        result[0].token_type,
        TokenType::Literal(Literal::Float {
            base: Base::Decimal,
            issues: NumericIssues {
                empty_exponent: Some(3),
                ..NumericIssues::default()
            },
        })
    );
    assert_eq!(tokens("0x1e+2")[0].token_type, int(Base::Hexadecimal));
}

#[test]
fn block_comments_nest_and_keep_the_outer_documentation_marker() {
    for (source, doc) in [
        ("/* */", false),
        ("/**/", true),
        ("/***/", true),
        ("/* outer /* inner */ outer */", false),
        ("/** outer /* inner */ outer */", true),
        ("/* outer /** inner */ outer */", false),
        ("/*/**/*/", false),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1, "{source}");
        assert_eq!(result[0].lexeme, source);
        assert_eq!(
            result[0].token_type,
            TokenType::Comment(Comment::Block {
                doc,
                unterminated: None
            }),
            "{source}"
        );
        assert_eq!(result[0].lexeme.as_ptr(), source.as_ptr());
    }
}

#[test]
fn block_comment_quotes_and_backslashes_do_not_shield_delimiters() {
    for (source, lexeme) in [
        (r#"/* "*/ tail"#, r#"/* "*/"#),
        (r"/* '\*/ tail", r"/* '\*/"),
        (r#"/* " /* inner */ " */ tail"#, r#"/* " /* inner */ " */"#),
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].lexeme, lexeme);
        assert_eq!(
            result[0].token_type,
            TokenType::Comment(Comment::Block {
                doc: false,
                unterminated: None
            })
        );
        assert_eq!(result[1].lexeme, "tail");
    }
}

#[test]
fn unterminated_block_comments_are_one_flagged_token_before_eof() {
    for source in [
        "/*",
        "/**",
        "/*/",
        "/* outer /* inner */",
        "/** outer /* inner */",
        "/*é\r\nβ\rend",
        "/*/*/",
    ] {
        let result = tokens(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].lexeme, source);
        assert_eq!(
            result[0].token_type,
            TokenType::Comment(Comment::Block {
                doc: source.starts_with("/**"),
                unterminated: Some(source.len()),
            })
        );
    }
}

#[test]
fn block_comments_preserve_multiline_byte_and_scalar_positions() {
    let source = "/*é\r\n/*β*/\r字*/x";
    let result = tokens(source);
    assert_eq!(result.len(), 2);
    assert_eq!(
        result[0].span,
        Span::new((0, 0).into(), (2, 3).into(), 0, 18)
    );
    assert_eq!(
        result[1].span,
        Span::new((2, 3).into(), (2, 4).into(), 18, 19)
    );
    assert_eq!(result[1].lexeme, "x");
}

#[test]
fn hash_comments_are_ordinary_line_comments_at_any_position() {
    for ending in ["\n", "\r\n", "\r"] {
        for prefix in [
            "# text  ",
            "## docs are not special",
            "#!/usr/bin/ogre",
            "# /* \" ' */ // text",
        ] {
            let source = format!("x{prefix}{ending}next");
            let result = tokens(&source);
            assert_eq!(result.len(), 3);
            assert_eq!(result[0].lexeme, "x");
            assert_eq!(
                result[1].token_type,
                TokenType::Comment(Comment::Line { doc: false })
            );
            assert_eq!(result[1].lexeme, prefix);
            assert_eq!(result[2].lexeme, "next");
            assert_eq!(result[2].span.start, LineColumn::new(1, 0));
        }
    }
    let result = tokens("☃#comment");
    assert_eq!(result[0].token_type, TokenType::Unknown);
    assert_eq!(result[1].lexeme, "#comment");
}

#[test]
fn comment_markers_are_raw_inside_quotes_and_line_comments() {
    let result = tokens(r##""# /* // */" '#' // /* no nesting"##);
    assert_eq!(result.len(), 3);
    assert_eq!(
        result[0].token_type,
        TokenType::Literal(Literal::String { unterminated: None })
    );
    assert_eq!(
        result[1].token_type,
        TokenType::Literal(Literal::Character {
            unterminated: None,
            line_break: None
        })
    );
    assert_eq!(result[2].lexeme, "// /* no nesting");
    assert_eq!(
        result[2].token_type,
        TokenType::Comment(Comment::Line { doc: false })
    );
    assert_eq!(
        tokens("*/").iter().map(|t| t.lexeme).collect::<Vec<_>>(),
        ["*", "/"]
    );
}
