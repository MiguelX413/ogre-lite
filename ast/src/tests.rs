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
fn arena_retains_borrowed_leaves_and_checked_ids() {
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
fn statements_and_blocks_require_existing_cross_arena_children() {
    let mut builder = AstBuilder::new("{}");
    assert_eq!(
        builder.alloc(
            ExprKind::Block {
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
    let typed = |text, separator| ExprKind::Typed {
        expression: name,
        annotation: Box::new(Annotation {
            separator: Some(separator),
            ty: TypeExpr {
                kind: TypeKind::Name(Name {
                    text,
                    kind: NameKind::Proper { underscore: None },
                }),
                span: span(4, 6),
            },
        }),
    };
    assert_eq!(
        builder.alloc(typed("U4", span(2, 3)), span(1, 6)),
        Err(BuildError::InvalidText)
    );
    assert_eq!(
        builder.alloc(typed("U3", span(6, 7)), span(1, 6)),
        Err(BuildError::InvalidSpan)
    );
    let parameter = builder.alloc(typed("U3", span(2, 3)), span(1, 6)).unwrap();
    let closure = |parameter, arrow| ExprKind::Closure {
        parameter,
        arrow,
        body,
    };
    let arrow = span(8, 10);
    for (kind, error) in [
        (closure(ExprId(3), arrow), BuildError::InvalidChild),
        (closure(parameter, span(8, 13)), BuildError::InvalidSpan),
    ] {
        assert_eq!(builder.alloc(kind, span(0, 12)), Err(error));
    }
    assert_eq!(builder.len(), 3);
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
    let alias = TypeAlias {
        keyword: span(0, 0),
        name: ExprId(0),
        assignment: None,
        target: TypeExpr {
            kind: TypeKind::Unit {
                open: span(0, 0),
                close: Some(span(2, 2)),
            },
            span: span(0, 1),
        },
        semicolon: None,
        span: span(0, 1),
    };
    assert_eq!(
        builder.validate_declaration(&Declaration::Type(alias)),
        Err(BuildError::InvalidSpan)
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
fn type_arguments_check_names_punctuation_and_children() {
    let mut builder = AstBuilder::new("IO(U3,)");
    builder.alloc(ExprKind::Error, span(0, 0)).unwrap();
    let name = |text| Name {
        text,
        kind: NameKind::Proper { underscore: None },
    };
    let check = |text, name_span, comma, close, argument| {
        builder.validate_declaration(&Declaration::Type(TypeAlias {
            keyword: span(0, 0),
            name: ExprId(0),
            assignment: None,
            target: TypeExpr {
                kind: TypeKind::Apply {
                    name: name(text),
                    name_span,
                    arguments: vec![TypeExpr {
                        kind: TypeKind::Name(name("U3")),
                        span: argument,
                    }],
                    commas: vec![comma],
                    open: span(2, 3),
                    close: Some(close),
                },
                span: span(0, 7),
            },
            semicolon: None,
            span: span(0, 7),
        }))
    };
    let (word, comma, close, argument) = (span(0, 2), span(5, 6), span(6, 7), span(3, 5));
    let outside = span(6, 9);
    assert_eq!(check("IO", word, comma, close, argument), Ok(()));
    for (result, error) in [
        (
            check("Io", word, comma, close, argument),
            BuildError::InvalidText,
        ),
        (
            check("IO", outside, comma, close, argument),
            BuildError::InvalidSpan,
        ),
        (
            check("IO", word, outside, close, argument),
            BuildError::InvalidSpan,
        ),
        (
            check("IO", word, comma, outside, argument),
            BuildError::InvalidSpan,
        ),
        (
            check("IO", word, comma, close, outside),
            BuildError::InvalidSpan,
        ),
        (
            check("IO", word, comma, close, span(3, 4)),
            BuildError::InvalidText,
        ),
    ] {
        assert_eq!(result, Err(error));
    }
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
