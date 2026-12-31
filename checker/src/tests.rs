use super::*;
use parser::parse_file;
use resolver::resolve;

fn check_source(source: &str) -> Checked {
    let file = parse_file(source);
    assert!(!file.has_errors(), "{source}: {:?}", file.diagnostics());
    check(&file, &resolve(&file))
}
/// The type of the last declaration, in a source without any problems.
#[track_caller]
fn last_type(source: &str) -> String {
    let checked = check_source(source);
    assert_eq!(checked.diagnostics(), [], "{source}");
    checked.types.last().cloned().flatten().expect("known type")
}
/// The message of each diagnostic, with the text that it marks.
fn problems(source: &str) -> Vec<(String, &str)> {
    check_source(source)
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            let span = diagnostic.span;
            let text = &source[span.byte_start..span.byte_end];
            (diagnostic.kind.to_string(), text)
        })
        .collect()
}
#[track_caller]
fn assert_problems(source: &str, expected: &[(&str, &str)]) {
    let found = problems(source);
    let found: Vec<_> = found
        .iter()
        .map(|(message, text)| (message.as_str(), *text))
        .collect();
    assert_eq!(found, expected, "{source}");
}

#[test]
fn types_are_values_with_types() {
    assert_eq!(last_type("const Word := U24;"), "$");
    assert_eq!(last_type("const Endo: $ -> $ := T => T -> T;"), "$ -> $");
    assert_eq!(last_type("const $Wrapper := $ -> $;"), "$$");
    assert_eq!(last_type("const Pair := U24 × Nat ⨿ Unit;"), "$");
    assert_eq!(last_type("const Make := U;"), "Nat -> $");
}

#[test]
fn types_are_computed() {
    let types = "const Word := U(24); const Endo: $ -> $ := T => T -> T;
        const $Wrapper := $ -> $; const ApplyTo: $Wrapper -> $ -> $ := F => T => F(T);
        const FromBits: Nat -> $ -> $ := n => T => U(n) -> T;";
    let cases = [
        ("Endo(Word)", "U24 -> U24"),
        ("ApplyTo(Endo)(I(8))", "I8 -> I8"),
        ("FromBits(8)(Word)", "U8 -> U24"),
        ("Endo(Endo(U1))", "(Bool -> Bool) -> Bool -> Bool"),
    ];
    for (ty, expected) in cases {
        let source = format!("{types} const f: {ty} := f;");
        assert_eq!(last_type(&source), expected);
    }
}

#[test]
fn closures_and_calls_agree_with_their_types() {
    let same = "const same: U24 -> U24 := x => x;";
    assert_eq!(last_type(&format!("{same} const a := same(5);")), "U24");
    assert_eq!(
        last_type("const first: U24 -> Nat -> U24 := a => _ => a; const f := first(1);"),
        "Nat -> U24"
    );
    assert_eq!(last_type("const f := (n: U24) => n;"), "U24 -> U24");
    assert_eq!(last_type("const a: Unit -> U24 := () => 1;"), "Unit -> U24");
    assert_problems(
        &format!("{same} const a := same(());"),
        &[("expected `U24`, found `Unit`", "()")],
    );
    assert_problems(
        "const a: U24 := 1; const b := a(2);",
        &[("this isn't a function, but has type `U24`", "a")],
    );
    assert_problems(
        "const a: U24 := x => x;",
        &[("expected `U24`, found `a function`", "x => x")],
    );
}

#[test]
fn numbers_take_their_type_from_their_surroundings() {
    assert_eq!(last_type("const five := 5;"), "Nat");
    assert_eq!(last_type("const a := (f => f)(5);"), "Nat");
    assert_eq!(
        last_type("const big: U(256) := 0xffff_ffff_ffff_ffff_ffff;"),
        "U256"
    );
    assert_eq!(
        last_type("const five := 5; const Word := U(five); const a: Word := 31;"),
        "U5"
    );
    assert_problems(
        "const a: U3 := 8; const b: I8 := 128; const c: Unit := 1;",
        &[
            ("this number doesn't fit in `U3`", "8"),
            ("this number doesn't fit in `I8`", "128"),
            ("expected `Unit`, found `a number`", "1"),
        ],
    );
    assert_problems(
        "const five := 5; const a: U24 := five;",
        &[("expected `U24`, found `Nat`", "five")],
    );
    assert_problems(
        "const A := U(0);const a: A := 1;",
        &[("an integer type needs at least one bit", "A")],
    );
}

#[test]
fn open_types_must_be_stated() {
    let needed = "nothing decides the type of this, so it must be stated";
    assert_problems("const same := x => x;", &[(needed, "x")]);
    assert_problems("const f: U24 := g(1); const g := x => f;", &[(needed, "x")]);
}

#[test]
fn constants_that_use_themselves_state_their_type() {
    let message = "this refers to itself, so its declaration must state its type";
    assert_problems("const a := b; const b := a;", &[(message, "a")]);
    assert_eq!(last_type("const f: U24 -> U24 := x => f(x);"), "U24 -> U24");
    assert_problems(
        "const A: $ := A; const a: A := 1;",
        &[("computing this needs its own result", "A")],
    );
}

#[test]
fn compile_time_work_has_a_limit() {
    let source = "const F: $ -> $ := T => F(T); const a: F(U24) := 1;";
    assert_problems(
        source,
        &[(
            "computing this at compile time takes too many steps",
            "F(U24)",
        )],
    );
}

#[test]
fn products_and_sums_differ_by_name_type_and_order() {
    let named = "const f: ((x: U24) × (y: Nat)) -> Unit := _ => ();";
    assert_eq!(
        last_type(&format!(
            "{named} const g: (x: U24) × (y: Nat) -> Unit := f;"
        )),
        "(x: U24) × (y: Nat) -> Unit"
    );
    for (other, shown) in [
        ("U24 × Nat", "U24 × Nat"),
        ("(y: Nat) × (x: U24)", "(y: Nat) × (x: U24)"),
        ("(x: U24) ⨿ (y: Nat)", "(x: U24) ⨿ (y: Nat)"),
    ] {
        let expected = format!("expected `{shown} -> Unit`, found `(x: U24) × (y: Nat) -> Unit`");
        assert_problems(
            &format!("{named} const g: {other} -> Unit := f;"),
            &[(&expected, "f")],
        );
    }
    // Only the first of these takes a product.
    assert_eq!(
        last_type("const A := ((x: U24)) -> U24; const f: A := f;"),
        "((x: U24)) -> U24"
    );
    assert_eq!(
        last_type("const A := (x: U24) -> U24; const f: A := f;"),
        "U24 -> U24"
    );
    assert_problems(
        "const A := (x: U24) × (x: U24);",
        &[("another part already has this name", "x")],
    );
}

#[test]
fn new_types_equal_only_themselves() {
    let types = "type A := U24; type B := U24; type Box: $ -> $ := T => (value: T);";
    assert_problems(
        &format!("{types} const f: A -> A := x => x; const g: B -> A := f;"),
        &[("expected `B -> A`, found `A -> A`", "f")],
    );
    assert_problems(
        &format!("{types} const f: Box(A) -> A := f; const g: Box(B) -> A := f;"),
        &[("expected `Box(B) -> A`, found `Box(A) -> A`", "f")],
    );
    assert_eq!(
        last_type("type List := (end: Unit) ⨿ (item: U24 × List);"),
        "$"
    );
    assert_problems(
        "type A: U24 := 1;",
        &[
            ("this is a value, so it needs a `snake_case` name", "A"),
            ("expected `$`, found `U24`", "U24"),
        ],
    );
}

#[test]
fn values_are_not_types() {
    assert_problems(
        "const five: Nat := 5; const a: five := 1;",
        &[("expected a type, found a value of type `Nat`", "five")],
    );
}

#[test]
fn names_show_what_they_stand_for() {
    assert_problems(
        "const word := U24; const Five: U24 := 5; const Wrapper := $ -> $;
        const F: $ -> $ := t => t;",
        &[
            ("this is a type, so it needs a `TitleCase` name", "word"),
            ("this is a value, so it needs a `snake_case` name", "Five"),
            ("this is a kind, so it needs a name like `$Name`", "Wrapper"),
            ("this is a type, so it needs a `TitleCase` name", "t"),
        ],
    );
}

#[test]
fn unsupported_declarations_are_reported_once() {
    let message = "the types here aren't checked yet";
    assert_problems(
        "const same: ∀T. T -> T := x => x; const a: U24 := same(same(1)); const b: U24 := ();",
        &[
            (message, "∀T. T -> T"),
            (message, "same"),
            ("expected `U24`, found `Unit`", "()"),
        ],
    );
    assert_problems(
        "const zero_of: (n: Nat) -> U(n) := _ => 0;",
        &[(message, "(n: Nat) -> U(n)")],
    );
}

#[test]
fn errors_cause_no_further_errors() {
    assert_problems(
        "const a := missing(1); const b: U24 := a; const c := x => a;",
        &[],
    );
    assert_problems(
        "const a: U24 := (); const b: Nat := a;",
        &[
            ("expected `U24`, found `Unit`", "()"),
            ("expected `Nat`, found `U24`", "a"),
        ],
    );
}

#[test]
fn long_inputs_do_not_overflow_the_stack() {
    let count = 5_000_usize;
    let constants = |value: &dyn Fn(usize) -> usize| {
        let lines: Vec<_> = (1..count)
            .map(|index| format!("const a{index} := a{};", value(index)))
            .collect();
        lines.concat()
    };
    let forwards = format!("const a0: U24 := 1; {}", constants(&|index| index - 1));
    assert!(!check_source(&forwards).has_errors());
    let backwards = format!(
        "{} const a{count}: U24 := 1;",
        constants(&|index| index + 1)
    );
    assert!(!check_source(&backwards).has_errors());
}
