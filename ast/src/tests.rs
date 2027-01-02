use super::*;
use syntax::LineColumn;

fn span(start: usize, end: usize) -> Span {
    Span::new(
        LineColumn::new(0, start),
        LineColumn::new(0, end),
        start,
        end,
    )
}

#[test]
fn expressions_keep_their_text() {
    let source = String::from("a+b");
    let mut builder = AstBuilder::new(&source);
    let name = |text| {
        ExprKind::Name(Name {
            text,
            kind: NameKind::Ordinary { uppercase: None },
        })
    };
    let a = builder.alloc(name(&source[..1]), span(0, 1)).unwrap();
    let b = builder.alloc(name(&source[2..]), span(2, 3)).unwrap();
    let root = builder
        .alloc(
            ExprKind::Binary {
                op: BinaryOp::Plus,
                op_span: span(1, 2),
                left: a,
                right: b,
            },
            span(0, 3),
        )
        .unwrap();
    let ast = builder.finish();
    assert_eq!(ast.len(), 3);
    assert_eq!(ast.get(root).unwrap().span, span(0, 3));
    assert_eq!(ast.get(ExprId(999)), None);
    let ExprKind::Name(leaf) = &ast.get(a).unwrap().kind else {
        panic!("expected name")
    };
    assert_eq!(leaf.text.as_ptr(), source.as_ptr());
    assert_eq!(
        ast.iter().map(|(id, _)| id.index()).collect::<Vec<_>>(),
        [0, 1, 2]
    );
}

#[test]
fn builder_rejects_cycles_and_out_of_bounds_spans() {
    let mut builder = AstBuilder::new("é");
    assert_eq!(
        builder.alloc(ExprKind::Error, span(0, 1)),
        Err(BuildError::InvalidSpan)
    );
    assert_eq!(
        builder.alloc(ExprKind::Error, span(0, 3)),
        Err(BuildError::InvalidSpan)
    );
    assert_eq!(
        builder.alloc(
            ExprKind::Unary {
                op: UnaryOp::Minus,
                op_span: span(0, 0),
                operand: ExprId(0)
            },
            span(0, 2)
        ),
        Err(BuildError::InvalidChild)
    );
    assert!(builder.is_empty());
}

#[test]
fn comparison_chains_require_links_from_one_tier() {
    let mut builder = AstBuilder::new("a");
    let a = builder.alloc(ExprKind::Error, span(0, 1)).unwrap();
    assert_eq!(
        builder.alloc(
            ExprKind::CompareChain {
                first: a,
                links: vec![]
            },
            span(0, 1)
        ),
        Err(BuildError::InvalidComparison)
    );
    let links = vec![
        ComparisonLink {
            op: ComparisonOp::Lt,
            op_span: span(0, 0),
            next: a,
        },
        ComparisonLink {
            op: ComparisonOp::Eq,
            op_span: span(0, 0),
            next: a,
        },
    ];
    assert_eq!(
        builder.alloc(ExprKind::CompareChain { first: a, links }, span(0, 1)),
        Err(BuildError::InvalidComparison)
    );
}

#[test]
fn comments_are_source_ordered_and_preserve_text() {
    let mut builder = AstBuilder::new("#a\n#b");
    let comment = AstComment {
        text: "#a",
        kind: Comment::Line { doc: false },
        span: span(0, 2),
    };
    builder.add_comment(comment).unwrap();
    assert_eq!(
        builder.add_comment(comment),
        Err(BuildError::UnorderedComment)
    );
    let ast = builder.finish();
    assert_eq!(ast.comments(), [comment]);
}

#[test]
fn failed_construction_does_not_change_the_arena() {
    let mut builder = AstBuilder::new("ab");
    let name = |text| {
        ExprKind::Name(Name {
            text,
            kind: NameKind::Ordinary { uppercase: None },
        })
    };
    assert_eq!(
        builder.alloc(name("b"), span(0, 1)),
        Err(BuildError::InvalidText)
    );
    let a = builder.alloc(name("a"), span(0, 1)).unwrap();
    assert_eq!(
        builder.alloc(
            ExprKind::Unary {
                op: UnaryOp::Minus,
                op_span: span(1, 2),
                operand: a
            },
            span(0, 1)
        ),
        Err(BuildError::InvalidSpan)
    );
    assert_eq!(builder.len(), 1);
    assert_eq!(builder.get(a).unwrap().span, span(0, 1));
}

#[test]
fn statements_and_blocks_need_existing_children() {
    let mut builder = AstBuilder::new("{}");
    assert_eq!(
        builder.alloc(
            ExprKind::Block {
                unsafety: None,
                marker: None,
                statements: vec![StmtId(0)],
                tail: None,
                open: span(0, 1),
                close: Some(span(1, 2)),
            },
            span(0, 2)
        ),
        Err(BuildError::InvalidChild)
    );
    let leaf = builder.alloc(ExprKind::Error, span(1, 1)).unwrap();
    let statement = builder
        .alloc_statement(
            StmtKind::Expression {
                expression: leaf,
                semicolon: None,
            },
            span(1, 1),
        )
        .unwrap();
    let root = builder
        .alloc(
            ExprKind::Block {
                unsafety: None,
                marker: None,
                statements: vec![statement],
                tail: Some(leaf),
                open: span(0, 1),
                close: Some(span(1, 2)),
            },
            span(0, 2),
        )
        .unwrap();
    let ast = builder.finish();
    assert!(ast.get(root).is_some());
    assert_eq!(ast.statements().len(), 1);
    assert_eq!(ast.statement(statement).unwrap().span, span(1, 1));
}

#[test]
fn closures_and_typed_patterns_check_their_parts() {
    let mut builder = AstBuilder::new("(x: U3) => x");
    let name = builder.alloc(ExprKind::Error, span(1, 2)).unwrap();
    let body = builder.alloc(ExprKind::Error, span(11, 12)).unwrap();
    let ty = builder.alloc(ExprKind::Error, span(4, 6)).unwrap();
    let typed = |ty, colon| ExprKind::Typed {
        expression: name,
        colon,
        ty,
        default: None,
    };
    assert_eq!(
        builder.alloc(typed(ExprId(3), span(2, 3)), span(1, 6)),
        Err(BuildError::InvalidChild)
    );
    assert_eq!(
        builder.alloc(typed(ty, span(6, 7)), span(1, 6)),
        Err(BuildError::InvalidSpan)
    );
    let parameter = builder.alloc(typed(ty, span(2, 3)), span(1, 6)).unwrap();
    let closure = |parameter, arrow| ExprKind::Closure {
        parameter,
        arrow,
        body,
    };
    let arrow = span(8, 10);
    for (kind, error) in [
        (closure(ExprId(4), arrow), BuildError::InvalidChild),
        (closure(parameter, span(8, 13)), BuildError::InvalidSpan),
    ] {
        assert_eq!(builder.alloc(kind, span(0, 12)), Err(error));
    }
    assert_eq!(builder.len(), 4);
    assert!(
        builder
            .alloc(closure(parameter, arrow), span(0, 12))
            .is_ok()
    );
}

#[test]
fn inline_declarations_reject_invalid_initializers_and_types() {
    let mut builder = AstBuilder::new("a");
    let declaration = Declaration::Const(Binding {
        keyword: span(0, 0),
        pattern: ExprId(0),
        annotation: None,
        assignment: None,
        initializer: ExprId(0),
        semicolon: None,
        span: span(0, 1),
    });
    assert_eq!(
        builder.validate_declaration(&declaration),
        Err(BuildError::InvalidChild)
    );
    builder.alloc(ExprKind::Error, span(0, 1)).unwrap();
    assert_eq!(builder.validate_declaration(&declaration), Ok(()));
    let missing = Binding {
        keyword: span(0, 0),
        pattern: ExprId(0),
        annotation: None,
        assignment: None,
        initializer: ExprId(1),
        semicolon: None,
        span: span(0, 1),
    };
    assert_eq!(
        builder.validate_declaration(&Declaration::Type(missing)),
        Err(BuildError::InvalidChild)
    );
    let inherited = |head| {
        Declaration::Inherited(Inherited {
            keyword: span(0, 0),
            head,
            semicolon: span(1, 1),
            span: span(0, 1),
        })
    };
    assert_eq!(builder.validate_declaration(&inherited(ExprId(0))), Ok(()));
    assert_eq!(
        builder.validate_declaration(&inherited(ExprId(1))),
        Err(BuildError::InvalidChild)
    );
}

#[test]
fn conditionals_check_children_and_keyword_spans() {
    let mut builder = AstBuilder::new("if a then b else c");
    let condition = builder.alloc(ExprKind::Error, span(3, 4)).unwrap();
    let then_branch = builder.alloc(ExprKind::Error, span(10, 11)).unwrap();
    let conditional = |then, else_keyword, expression| ExprKind::If {
        form: IfForm::Leading { then: Some(then) },
        keyword: span(0, 2),
        condition,
        then_branch,
        else_branch: Some(ElseBranch {
            keyword: else_keyword,
            expression,
        }),
    };
    let missing = conditional(span(5, 9), span(12, 16), ExprId(2));
    assert_eq!(
        builder.alloc(missing, span(0, 18)),
        Err(BuildError::InvalidChild)
    );
    let otherwise = builder.alloc(ExprKind::Error, span(17, 18)).unwrap();
    for (then, else_keyword) in [(span(5, 99), span(12, 16)), (span(5, 9), span(12, 99))] {
        assert_eq!(
            builder.alloc(conditional(then, else_keyword, otherwise), span(0, 18)),
            Err(BuildError::InvalidSpan)
        );
    }
    let valid = conditional(span(5, 9), span(12, 16), otherwise);
    assert_eq!(
        builder.alloc(valid.clone(), span(0, 17)),
        Err(BuildError::InvalidSpan)
    );
    assert_eq!(builder.len(), 3);
    assert!(builder.alloc(valid, span(0, 18)).is_ok());
}

#[test]
fn function_types_and_declared_types_check_their_parts() {
    let mut builder = AstBuilder::new("A -> B");
    let parameter = builder.alloc(ExprKind::Error, span(0, 1)).unwrap();
    let result = builder.alloc(ExprKind::Error, span(5, 6)).unwrap();
    let function = |arrow, result| ExprKind::Arrow {
        unsafety: None,
        calls: Calls::Many,
        parameter,
        arrow,
        result,
    };
    let arrow = span(2, 4);
    for (kind, whole, error) in [
        (
            function(arrow, ExprId(2)),
            span(0, 6),
            BuildError::InvalidChild,
        ),
        (
            function(span(5, 7), result),
            span(0, 6),
            BuildError::InvalidSpan,
        ),
        (function(arrow, result), span(0, 5), BuildError::InvalidSpan),
    ] {
        assert_eq!(builder.alloc(kind, whole), Err(error));
    }
    let unsafety = ExprKind::Arrow {
        unsafety: Some(span(0, 6)),
        calls: Calls::Many,
        parameter,
        arrow,
        result,
    };
    assert_eq!(
        builder.alloc(unsafety, span(0, 5)),
        Err(BuildError::InvalidSpan)
    );
    let ty = builder.alloc(function(arrow, result), span(0, 6)).unwrap();
    let declaration = |colon, ty| {
        Declaration::Const(Binding {
            keyword: span(0, 0),
            pattern: parameter,
            annotation: Some(Annotation { colon, ty }),
            assignment: None,
            initializer: result,
            semicolon: None,
            span: span(0, 6),
        })
    };
    assert_eq!(builder.validate_declaration(&declaration(None, ty)), Ok(()));
    assert_eq!(
        builder.validate_declaration(&declaration(None, ExprId(3))),
        Err(BuildError::InvalidChild)
    );
    assert_eq!(
        builder.validate_declaration(&declaration(Some(span(6, 7)), ty)),
        Err(BuildError::InvalidSpan)
    );
}

#[test]
fn action_blocks_check_markers_and_bindings() {
    let source = "@{ let a <- b; }";
    let mut builder = AstBuilder::new(source);
    let bind = |pattern, arrow| {
        StmtKind::Bind(Binding {
            keyword: span(3, 6),
            pattern,
            annotation: None,
            assignment: Some(arrow),
            initializer: ExprId(1),
            semicolon: Some(span(13, 14)),
            span: span(3, 14),
        })
    };
    let pattern = builder.alloc(ExprKind::Error, span(7, 8)).unwrap();
    let whole = span(3, 14);
    let arrow = span(9, 11);
    assert_eq!(
        builder.alloc_statement(bind(pattern, arrow), whole),
        Err(BuildError::InvalidChild)
    );
    builder.alloc(ExprKind::Error, span(12, 13)).unwrap();
    assert_eq!(
        builder.alloc_statement(bind(ExprId(2), arrow), whole),
        Err(BuildError::InvalidChild)
    );
    assert_eq!(
        builder.alloc_statement(bind(pattern, span(9, 15)), whole),
        Err(BuildError::InvalidSpan)
    );
    let statement = builder
        .alloc_statement(bind(pattern, arrow), whole)
        .unwrap();
    let block = |marker| ExprKind::Block {
        unsafety: None,
        marker: Some(marker),
        statements: vec![statement],
        tail: None,
        open: span(1, 2),
        close: Some(span(15, 16)),
    };
    assert_eq!(
        builder.alloc(block(span(0, 1)), span(1, 16)),
        Err(BuildError::InvalidSpan)
    );
    assert!(builder.alloc(block(span(0, 1)), span(0, 16)).is_ok());
}

#[test]
fn quantifiers_and_constraints_check_their_parts() {
    let mut builder = AstBuilder::new("∀T. T where p");
    // `∀` takes three bytes but one column.
    let at = |start: usize, end: usize| {
        Span::new(
            LineColumn::new(0, start.saturating_sub(2)),
            LineColumn::new(0, end - 2),
            start,
            end,
        )
    };
    let keyword = at(0, 3);
    let binder = builder.alloc(ExprKind::Error, at(3, 4)).unwrap();
    let base = builder.alloc(ExprKind::Error, at(6, 7)).unwrap();
    let condition = builder.alloc(ExprKind::Error, at(14, 15)).unwrap();
    let constrained = |keyword| ExprKind::Where {
        base,
        keyword,
        condition,
    };
    assert_eq!(
        builder.alloc(constrained(at(8, 13)), at(6, 14)),
        Err(BuildError::InvalidSpan)
    );
    let body = builder.alloc(constrained(at(8, 13)), at(6, 15)).unwrap();
    let for_all = |dot, body| ExprKind::ForAll {
        keyword,
        binder,
        dot,
        body,
    };
    for (kind, error) in [
        (for_all(None, ExprId(4)), BuildError::InvalidChild),
        (for_all(Some(at(15, 16)), body), BuildError::InvalidSpan),
    ] {
        assert_eq!(builder.alloc(kind, at(0, 15)), Err(error));
    }
    assert!(
        builder
            .alloc(for_all(Some(at(4, 5)), body), at(0, 15))
            .is_ok()
    );
}

#[test]
fn matches_check_their_closures_and_commas() {
    let mut builder = AstBuilder::new("match { a, b }");
    let first = builder.alloc(ExprKind::Error, span(8, 9)).unwrap();
    let second = builder.alloc(ExprKind::Error, span(11, 12)).unwrap();
    let function = |second, comma| ExprKind::Match {
        keyword: span(0, 5),
        closures: vec![first, second],
        commas: vec![comma],
        open: span(6, 7),
        close: Some(span(13, 14)),
    };
    let comma = span(9, 10);
    for (kind, parent, error) in [
        (
            function(ExprId(2), comma),
            span(0, 14),
            BuildError::InvalidChild,
        ),
        (
            function(second, span(9, 15)),
            span(0, 14),
            BuildError::InvalidSpan,
        ),
        (
            function(second, comma),
            span(0, 13),
            BuildError::InvalidSpan,
        ),
    ] {
        assert_eq!(builder.alloc(kind, parent), Err(error));
    }
    assert!(builder.alloc(function(second, comma), span(0, 14)).is_ok());
}

#[test]
fn documentation_offsets_do_not_depend_on_comment_storage() {
    for newline in ["\n", "\r\n", "\r"] {
        let cases = [
            vec![
                "/// ```error".to_owned(),
                "/// true".to_owned(),
                "/// ```".to_owned(),
            ],
            vec![["/** é", " * ```error", " * true", " * ```", " */"].join(newline)],
            vec![["/**", "    ```error", "    true", "    ```", "*/"].join(newline)],
            vec![["/** ```error", " true", " ```", " */"].join(newline)],
        ];
        for comments in cases {
            let prefix = format!("/* 😀 */{newline}");
            let source = format!("{prefix}{}", comments.join(newline));
            let mut builder = AstBuilder::new(&source);
            let mut offset = prefix.len();
            for text in &comments {
                let mut start = LineColumn::default();
                start.advance(&source[..offset]);
                let mut end = start;
                end.advance(text);
                let kind = if text.starts_with("///") {
                    syntax::Comment::Line { doc: true }
                } else {
                    syntax::Comment::Block {
                        doc: true,
                        unterminated: None,
                    }
                };
                builder
                    .add_comment(AstComment {
                        text,
                        kind,
                        span: Span::new(start, end, offset, offset + text.len()),
                    })
                    .unwrap();
                offset += text.len() + newline.len();
            }
            let ast = builder.finish();
            let examples = ast.examples();
            assert_eq!(examples.len(), 1, "{source}");
            let example = &examples[0];
            let start = source.find("true").unwrap();
            assert_eq!(example.lines.len(), 1, "{source}");
            assert_eq!(example.lines[0], start..start + 4, "{source}");
            assert_eq!(example.start, source.find("```").unwrap());
            assert!(example.expects_error);
            let masked = example.source(&source);
            assert_eq!(&masked[start..], "true");
        }
    }
}
