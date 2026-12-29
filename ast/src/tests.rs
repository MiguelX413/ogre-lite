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
