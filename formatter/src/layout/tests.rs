use super::*;

/// Lays out `name := body` with a body that can split before `+`.
fn binding(body: Body) -> Layout<'static> {
    let mut layout = Layout::default();
    layout.text("name :=");
    layout.open(Region::Body(body));
    layout.open(Region::Chain);
    layout.text("first");
    layout.line();
    layout.text("+ second");
    layout.close();
    layout.close();
    layout.text(";");
    layout
}

fn list(items: &[&'static str]) -> Layout<'static> {
    let mut layout = Layout::default();
    layout.open(Region::Group);
    layout.text("(");
    layout.open(Region::Indent);
    layout.soft_line();
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            layout.text(",");
            layout.line();
        }
        layout.text(item);
    }
    layout.trailing_comma();
    layout.close();
    layout.soft_line();
    layout.text(")");
    layout.close();
    layout
}

#[test]
fn bodies_move_before_they_split() {
    let below = binding(Body::Below);
    assert_eq!(below.clone().render(23), "name := first + second;\n");
    assert_eq!(below.clone().render(22), "name :=\n    first + second;\n");
    assert_eq!(below.clone().render(19), "name :=\n    first + second;\n");
    // The chain already has the line to itself, so it isn't indented again.
    assert_eq!(below.render(18), "name :=\n    first\n    + second;\n");
}

#[test]
fn bodies_can_stay_beside_what_introduces_them() {
    let whole = binding(Body::BelowIfWhole);
    assert_eq!(whole.clone().render(19), "name :=\n    first + second;\n");
    assert_eq!(whole.clone().render(18), "name := first\n    + second;\n");
    // `name := first` has 13 columns.
    assert_eq!(whole.render(12), "name :=\n    first\n    + second;\n");
    assert_eq!(
        binding(Body::Beside).render(22),
        "name := first\n    + second;\n"
    );
}

#[test]
fn lists_gain_a_comma_when_split() {
    assert_eq!(list(&["one", "two"]).render(10), "(one, two)\n");
    assert_eq!(
        list(&["one", "two"]).render(9),
        "(\n    one,\n    two,\n)\n"
    );
}

#[test]
fn width_counts_characters() {
    assert_eq!(list(&["×××", "⨿⨿⨿"]).render(10), "(×××, ⨿⨿⨿)\n");
}

#[test]
fn hard_lines_split_every_region_around_them() {
    let mut layout = Layout::default();
    layout.open(Region::Group);
    layout.text("a");
    layout.line();
    layout.open(Region::Group);
    layout.text("b");
    layout.hard_line(1);
    layout.text("c");
    layout.close();
    layout.line();
    layout.open(Region::Group);
    layout.text("d");
    layout.line();
    layout.text("e");
    layout.close();
    layout.close();
    assert_eq!(layout.render(80), "a\nb\n\nc\nd e\n");
}

#[test]
fn nothing_follows_a_comment_on_its_line() {
    let mut layout = Layout::default();
    layout.open(Region::Group);
    layout.text("a");
    layout.comment_after("/* one */", true, false);
    layout.comment_after("# two", false, true);
    layout.space();
    layout.text("b");
    layout.fresh_line(0);
    layout.comment_line("# three", 1);
    layout.fresh_line(0);
    layout.comment_line("# four", 0);
    layout.text("c");
    layout.close();
    assert_eq!(
        layout.render(80),
        "a    /* one */ # two\nb\n# three\n\n# four\nc\n"
    );
}

#[test]
fn comments_do_not_count_as_width() {
    let mut layout = binding(Body::Below);
    layout.comment_after("# a comment beyond the last column", true, true);
    assert_eq!(
        layout.render(23),
        "name := first + second;    # a comment beyond the last column\n"
    );
}

#[test]
fn text_can_span_lines() {
    let mut layout = Layout::default();
    layout.text("\"long first line\nab\"");
    layout.open(Region::Chain);
    layout.line();
    layout.text("+ c");
    layout.close();
    assert_eq!(layout.render(7), "\"long first line\nab\" + c\n");
}

#[test]
fn whitespace_needs_text_around_it() {
    let mut layout = Layout::default();
    layout.hard_line(2);
    layout.text("a");
    layout.space();
    layout.hard_line(0);
    assert_eq!(layout.render(80), "a\n");
    assert_eq!(Layout::default().render(80), "");
}
