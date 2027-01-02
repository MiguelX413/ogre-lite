use super::*;
use parser::parse_file;
use resolver::resolve;

/// Gives a value of any type, for tests that only need its type.
const ANY: &str = "const any: ∀T. Unit -> T := () => any();";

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
pub(crate) fn problems(source: &str) -> Vec<(String, &str)> {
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
pub(crate) fn assert_problems(source: &str, expected: &[(&str, &str)]) {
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
        let source = format!("{ANY} {types} const f: {ty} := any();");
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
    assert_eq!(last_type("const a: U3 := (f => f)(5);"), "U3");
    assert_eq!(
        last_type("const big: U(256) := 0xffff_ffff_ffff_ffff_ffff;"),
        "U256"
    );
    assert_eq!(
        last_type("const five: Nat := 5; const Word := U(five); const a: Word := 31;"),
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
        "const five: Nat := 5; const a: U24 := five;",
        &[("expected `U24`, found `Int`", "five")],
    );
    assert_problems(
        "const A := U(-1); const a: A := 1;",
        &[("this doesn't meet the condition of `Nat`", "-1")],
    );
}

#[test]
fn types_without_bits_have_only_zero() {
    assert_eq!(last_type("const a: U0 := 0;"), "U0");
    assert_eq!(last_type("const A := I(1 - 1); const a: A := 0;"), "I0");
    for ty in ["U0", "I0"] {
        assert_computes(ty, "0 - 0 * ~0", "0");
        assert_computes("U8", &format!("U8::from({ty}::wrapping_from(255))"), "0");
        assert_problems(&format!("const f: {ty} -> U8 := match {{ 0 => 1 }};"), &[]);
        assert_problems(
            &format!(
                "const f := (n: {ty}) => (I0::from(n), U0::from(n), I1::from(n), U8::from(n));"
            ),
            &[],
        );
        let source =
            format!("const a: {ty} := 1; const b: {ty} := -1; const f: {ty} -> U8 := match {{}};");
        let expected = format!("this number doesn't fit in `{ty}`");
        assert_problems(
            &source,
            &[
                (&expected, "1"),
                (&expected, "-1"),
                ("nothing covers `_`", "match"),
            ],
        );
    }
    let generic = "const f: ∀(n: Nat). U(n) -> U(n) := x =>";
    assert_problems(&format!("{generic} x + 0;"), &[]);
    assert_problems(
        &format!("{generic} x + 1;"),
        &[("this number might not fit in `U(n)`", "1")],
    );
}

#[test]
fn numbers_only_have_integer_types() {
    for (expression, problem) in [
        ("1 + ()", ("expected `a number`, found `Unit`", "()")),
        (
            "1 + (2, 3)",
            ("expected `a number`, found `_ × _`", "(2, 3)"),
        ),
        (
            "1 + (x => x)",
            ("expected `a number`, found `a function`", "x => x"),
        ),
        (
            "1(2)",
            ("this isn't a function, but has type `a number`", "1"),
        ),
        ("{ let n := 1; n.x }", ("`a number` has no `x`", "x")),
        (
            "{ let T: 5 := 1; 2 }",
            ("expected a type, found a value of type `a number`", "5"),
        ),
    ] {
        assert_problems(&format!("const a: U8 := {expression};"), &[problem]);
    }
}

#[test]
fn open_types_must_be_stated() {
    let needed = "nothing decides the type of this, so it must be stated";
    assert_problems("const same := x => x;", &[(needed, "x")]);
    assert_problems("const f: U24 := 1; const g := x => f;", &[(needed, "x")]);
}

#[test]
fn constants_can_leave_out_a_type_that_is_clear() {
    let add = "const add: U24 -> U24 -> U24 := x => y => x + y;";
    for (value, ty) in [
        ("U24", "$"),
        ("$ -> $", "$$"),
        ("add(2)(3)", "U24"),
        ("add(2)", "U24 -> U24"),
        ("(x: U24) => x + 1", "U24 -> U24"),
        ("add(1)(match { 0 => 1, n => n }(5))", "U24"),
        // Numbers and closures inside the value aren't part of its type.
        (
            "(x: U24) => { let n := 5; let f := y => add(x)(y); f(1) }",
            "U24 -> U24",
        ),
        (
            "{ let widths := (1, 2); U8::wrapping_from(widths.0) }",
            "U8",
        ),
        ("(f => f(1))(add)", "U24 -> U24"),
        ("(x => x)(add(1)(2))", "U24"),
    ] {
        let name = if ty == "$" {
            "A"
        } else if ty == "$$" {
            "$A"
        } else {
            "a"
        };
        assert_eq!(
            last_type(&format!("{add} const {name} := {value};")),
            ty,
            "{value}"
        );
    }
}

#[test]
fn constants_state_types_that_are_not_clear() {
    let needed = "nothing decides the type of this, so it must be stated";
    let parameter = "this must state its type, which seems to be `U24`";
    for (value, problem) in [
        ("5", (needed, "5")),
        ("-1", (needed, "-1")),
        ("(add(1)(2), 5)", (needed, "5")),
        ("x => x + 1", (needed, "x")),
        ("(x: U24) => 1", (needed, "1")),
        ("(f => f)(5)", (needed, "f")),
        ("x => add(x)(1)", (parameter, "x")),
        ("(x: U24) => y => add(x)(y)", (parameter, "y")),
        ("(add, x => add(x)(1))", (parameter, "x")),
        ("match { 0 => 1, n => add(n)(1) }", (parameter, "n")),
        ("{ let f := x => add(x)(1); f }", (parameter, "x")),
    ] {
        let source =
            format!("const add: U24 -> U24 -> U24 := x => y => x + y; const a := {value};");
        assert_problems(&source, &[problem]);
    }
    // Which instance to use depends on the type of the numbers.
    let instance = "class Num: $ -> $ := T => ((+): T -> T -> T);
        instance Num(U24 × U24) := ((+) := a => b => a); const a := (1, 2) + (3, 4);";
    assert!(problems(instance).contains(&(needed.to_owned(), "1")));
    // A constant that uses it has no problem of its own.
    assert_problems("const n := 5; const m: U24 := n;", &[(needed, "5")]);
}

#[test]
fn constants_that_use_themselves_state_their_type() {
    let message = "this refers to itself, so its declaration must state its type";
    assert_problems("const a := b; const b := a;", &[(message, "a")]);
    assert_eq!(last_type("const f: U24 -> U24 := x => f(x);"), "U24 -> U24");
    assert_problems(
        "const A: $ := A; const a: A := 1;",
        &[("the value of this constant depends on itself", "A")],
    );
}

#[test]
fn constants_cannot_depend_on_their_own_value() {
    let message = "the value of this constant depends on itself";
    for (source, name) in [
        ("const a: U24 := a;", "a"),
        ("const a: U24 := b + 1; const b: U24 := a;", "a"),
        ("const a: U24 := f(1); const f: U24 -> U24 := _ => a;", "a"),
        ("const f: U24 -> U24 := f;", "f"),
        ("const a: U24 × U24 := (1, a.0);", "a"),
        ("const a: U24 := { let b := a; b };", "a"),
        ("const a: IO(U24) := @{ let x <- a; ret x; };", "a"),
        ("const a: IO(U24) := @{ a };", "a"),
        ("const n: Nat := n; const x: U(n) := 1;", "n"),
        // Only the constants in the circle are wrong, and one of them is enough.
        (
            "const c: U24 := a; const a: U24 := b; const b: U24 := a;",
            "a",
        ),
    ] {
        assert_problems(source, &[(message, name)]);
    }
    for source in [
        "const f: U24 -> U24 := x => f(x);",
        "const f: U24 -> U24 := x => g(x); const g: U24 -> U24 := x => f(x);",
        // This never finishes, which isn't the same.
        "const f: U24 -> U24 := x => f(x); const a: U24 := f(1);",
        // Later steps are only needed when the action runs.
        "const step: IO(Unit) := IO::pure(()); const again: IO(Unit) := @{ step; again };",
        "const step: IO(Unit) := IO::pure(()); const again: IO(Unit) := step >>= _ => again;",
        "const a: U24 := if true then 1 else a;",
        "type List := (end: Unit) ⨿ (item: U24 × Box(List));",
    ] {
        assert_problems(source, &[]);
    }
}

#[test]
fn compile_time_work_has_a_limit() {
    let source = "const F: $ -> $ := T => F(T); const a: F(U24) := 1;";
    assert_problems(
        source,
        &[
            (
                "this might never end, since nothing shows that an argument gets smaller",
                "F",
            ),
            (
                "computing this at compile time takes too many steps",
                "F(U24)",
            ),
        ],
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
        last_type("const A := ((x: U24)) -> U24; const f: A := x => x.x;"),
        "((x: U24)) -> U24"
    );
    assert_eq!(
        last_type("const A := (x: U24) -> U24; const f: A := x => x;"),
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
        &format!("{types} const f: Box(A) -> A := x => x.value; const g: Box(B) -> A := f;"),
        &[("expected `Box(B) -> A`, found `Box(A) -> A`", "f")],
    );
    assert_eq!(
        last_type("type List := (end: Unit) ⨿ (item: U24 × Box(List));"),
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
        &[("expected a type, found a value of type `Int`", "five")],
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
        r#"const same: U("a") -> U24 := _ => 1; const a: U24 := same(1);
        const b: U24 := ();"#,
        &[
            (message, r#""a""#),
            (message, "same"),
            ("expected `U24`, found `Unit`", "()"),
        ],
    );
    // The type of the argument decides the width only after the type of the result is needed.
    assert_problems(
        "class Size: $ -> $ := _ => (size: Nat); instance Size(U8) := (size := 8);
        const f: (n: Nat) -> U(n) := _ => 0; const g: ∀T where T is Size. T -> U(T::size) := _ => f(T::size);
        const a: U8 := g(U8::from(1)); const h: ∀T where T is Size. T -> U8 := _ => f(T::size);",
        &[(message, "g(U8::from(1))"), ("expected `U8`, found `U(T::size)`", "f(T::size)")],
    );
}

#[test]
fn numbers_must_fit_in_every_width() {
    // Each is accepted exactly if the smallest width has the number.
    for (letter, number, needed) in [
        ("U", "0", 0_u32),
        ("U", "1", 1),
        ("U", "200", 8),
        ("U", "256", 9),
        ("I", "0", 0),
        ("I", "-1", 1),
        ("I", "1", 2),
        ("I", "127", 8),
        ("I", "-128", 8),
        ("I", "128", 9),
        ("I", "-129", 9),
    ] {
        let problem = format!("this number might not fit in `{letter}(n)`");
        for least in 0..12_u32 {
            for source in [
                format!(
                    "const f: ∀(n: Nat) where n >= {least}. {letter}(n) -> {letter}(n) := x => x + {number};"
                ),
                format!(
                    "const f: ∀(n: Nat) where n >= {least}. {letter}(n) -> U8 := match {{ {number} => 1, _ => 0 }};"
                ),
            ] {
                let expected = if least >= needed {
                    vec![]
                } else {
                    vec![(problem.as_str(), number)]
                };
                assert_problems(&source, &expected);
            }
        }
    }
    for source in [
        "const f: (n: Nat) -> U(n) := n => if n > 0 then 1 else 0;",
        "const f: (n: Nat) -> U(2 * n + 1) := _ => 1;",
        "const f: (n: Nat) where n > 0 -> (x: U(n)) where x != 1 -> Nat := n => _ => n;",
        "class One: $ -> $ := T => (only: T); instance ∀(n: Nat) where n > 0. One(U(n)) := (only := 1);
        const a: U8 := U8::only;",
        // A default only has to fit for the instances that use it.
        "class Size: $ -> $ := T => (size: Nat) × (mark: U(size) := 1); instance Size(U8) := (size := 8);",
    ] {
        assert_problems(source, &[]);
    }
    assert_problems(
        "const f: (n: Nat) -> U(n) := n => if n > 0 then 0 else 1;",
        &[("this number might not fit in `U(n)`", "1")],
    );
    // No width is enough for this one.
    assert_problems(
        "const f: ∀(n: Nat) where n > 99. U(n) -> U(n) := x => x + -1;",
        &[("this number doesn't fit in `U(n)`", "-1")],
    );
    let instance = "instance Size(U8) := (size := 0);";
    assert_problems(
        &format!("class Size: $ -> $ := T => (size: Nat) × (mark: U(size) := 1); {instance}"),
        &[(
            "this instance needs its own `mark`, since the default has a problem: \
            this number doesn't fit in `U0`",
            "Size(U8)",
        )],
    );
}

#[test]
fn conversions_compare_widths() {
    let problem = |target: &str| format!("this number might not fit in `{target}`");
    let check = |source: String, target: &str, fits: bool| {
        let problem = problem(target);
        let expected = [(problem.as_str(), "x")];
        assert_problems(&source, if fits { &[] } else { &expected });
    };
    // Whether every number of a type with the first width fits with the second one.
    let all_fit = |from: &str, to: &str, first: u32, second: u32| match (from, to) {
        ("U", "I") => first < second,
        ("I", "U") => false,
        _ => first <= second,
    };
    for (from, to) in [("U", "U"), ("U", "I"), ("I", "U"), ("I", "I")] {
        for first in 1..6_u32 {
            for second in 1..6_u32 {
                let fits = all_fit(from, to, first, second);
                check(
                    format!(
                        "const f: ∀(n: Nat) where n <= {first}. {from}(n) -> {to}({second}) :=
                            x => {to}({second})::from(x);"
                    ),
                    &if (to, second) == ("U", 1) {
                        "Bool".to_owned()
                    } else {
                        format!("{to}{second}")
                    },
                    fits,
                );
                check(
                    format!(
                        "const f: (n: Nat) where n >= {second} -> {from}({first}) -> {to}(n) :=
                            n => x => {to}(n)::from(x);"
                    ),
                    &format!("{to}(n)"),
                    fits,
                );
                check(
                    format!(
                        "const f: (n: Nat) -> {from}(n + {first}) -> {to}(n + {second}) :=
                            n => x => {to}(n + {second})::from(x);"
                    ),
                    &format!("{to}(n + {second})"),
                    fits,
                );
            }
        }
    }
    for source in [
        "const f: (n: Nat) -> I(n) -> U(n) := n => x => if x >= 0 then U(n)::from(x) else 0;",
        "const f: (n: Nat) -> U(n) -> U(n + 1) := n => U(n + 1)::from;",
        "const f: ∀(n: Nat). ∀(m: Nat). U(n) -> U(m) := x => if n <= m then U(m)::from(x) else 0;",
        "const f: (n: Nat) where n > 0 -> U(n) := n => U(n)::from(1);",
        "const f: (n: Nat) -> U(n) := n => U(n)::wrapping_from(300);
        const a: U(Nat::from(f(8)) - 41) := 7;",
    ] {
        assert_problems(source, &[]);
    }
    let target = problem("U(n)");
    for (source, place) in [
        ("const f: (n: Nat) -> U(n) := n => U(n)::from(1);", "1"),
        (
            "const f: (n: Nat) -> Int -> U(n) := n => x => U(n)::from(x);",
            "x",
        ),
        (
            "const f: (n: Nat) -> I(n) -> U(n) := n => x => U(n)::from(x);",
            "x",
        ),
    ] {
        assert_problems(source, &[(&target, place)]);
    }
}

#[test]
fn operators_on_unknown_widths_are_not_computed() {
    // `1 + 1` is 0 in a `U1`.
    for (ty, value) in [
        ("U(n)", "7 / (1 + 1)"),
        ("I(n)", "3 / -(1)"),
        ("I(n)", "3 / ~(1)"),
    ] {
        assert_problems(
            &format!("const f: ∀(n: Nat) where n > 2. {ty} -> {ty} := _ => {value};"),
            &[("this could divide by zero", value)],
        );
    }
    assert_problems(
        "const f: (n: Nat) where n > 0 -> U(n) := n => 1 + 1; const a: U(Nat::from(f(1)) + 1) := 1;
        const b: U(Nat::from(f(2)) + 1) := 7;",
        &[],
    );
}

#[test]
fn types_in_classes_can_use_their_operations() {
    let class = "class Size: $ -> $ := T => (size: Nat) × (mark: U(T::size)";
    for source in [
        format!("{class}); instance Size(U8) := (size := 8, mark := 0); const a: U8 := U8::mark;"),
        format!("{class} := 1); instance Size(U8) := (size := 8); const a: U8 := U8::mark;"),
        format!(
            "{class} := 1); instance ∀(n: Nat) where n > 0. Size(U(n)) := (size := n);
            const a: U8 := U8::mark; const b: U3 := U3::mark;"
        ),
        format!(
            "{class} := 1); type Byte := U8; instance Size(U8) := (size := 3); instance Size(Byte);
            const a: U3 := Byte::mark;"
        ),
        // The class doesn't write its parts one by one.
        "const Parts: $ -> $ := T => (size: Nat) × (mark: T); class Size: $ -> $ := Parts;
        instance Size(U8) := (size := 8, mark := 9); const a: U(U8::size) := U8::mark;"
            .to_owned(),
    ] {
        assert_problems(&source, &[]);
    }
    // The type of this number needs the instance that it is in.
    assert_problems(
        &format!("{class}); instance Size(U8) := (size := 8, mark := 200);"),
        &[("the types here aren't checked yet", "200")],
    );
    assert_problems(
        &format!("{class} := 1); instance Size(U8) := (size := 0);"),
        &[(
            "this instance needs its own `mark`, since the default has a problem: \
            this number doesn't fit in `U0`",
            "Size(U8)",
        )],
    );
}

#[test]
fn ignored_arguments_still_decide_types() {
    for source in [
        "const f: (n: Nat) where n > 1 -> U(n) := _ => 1 + 1; const a: U(Nat::from(f(2)) + 1) := 7;",
        "const f: (n: Nat) -> U(n) -> U(n) := _ => x => x + x; const a: U(Nat::from(f(2)(3)) + 1) := 7;",
        "const f: (n: Nat) where n > 1 -> U(n) := match { 5 => 0, _ => 1 + 1 };
        const a: U(Nat::from(f(2)) + 1) := 7;",
        "const f: (n: Nat) × (m: Nat) where n > 1 && m > 1 -> U(n) := (n := _, m := _) => 1 + 1;
        const a: U(Nat::from(f(n := 2, m := 3)) + 1) := 7;",
    ] {
        assert_problems(source, &[]);
    }
    // `1 + 1` wraps around to 0 here.
    assert_problems(
        "const f: (n: Nat) where n > 0 -> U(n) := _ => 1 + 1; const a: U(Nat::from(f(1))) := 1;",
        &[("this number doesn't fit in `U0`", "1")],
    );
}

#[test]
fn patterns_can_list_the_numbers_of_an_unknown_width() {
    for (letter, signed) in [("U", false), ("I", true)] {
        for width in 0..4_u32 {
            let count = 1_i32 << width;
            let least = if signed { -(count / 2_i32) } else { 0_i32 };
            let numbers: Vec<_> = (least..least + count).collect();
            let list = |left_out: Option<i32>| {
                let numbers = numbers.iter().filter(|number| Some(**number) != left_out);
                let closures: Vec<_> = numbers.map(|number| format!("{number} => 0")).collect();
                format!(
                    "const f: ∀(n: Nat) where n == {width}. {letter}(n) -> U8 := match {{ {} }};",
                    closures.join(", ")
                )
            };
            assert_problems(&list(None), &[]);
            // Without any patterns, the example is `_`.
            for number in numbers.iter().filter(|_| width > 0) {
                let problem = format!("nothing covers `{number}`");
                assert_problems(&list(Some(*number)), &[(&problem, "match")]);
            }
        }
    }
    for source in [
        "const f: ∀(n: Nat) where n == 1. ((x: U(n)) where x != 0) -> U8 := match { 1 => 1 };",
        "const f: ∀(n: Nat) where n == 1. U(n) × Option(U(n)) -> U8 := match {
            (0, _) => 1, (_, Option::none()) => 2, (1, Option::some(0)) => 3, (1, Option::some(1)) => 4
        };",
        "const f: (n: Nat) -> U(n) -> U8 := n => if n == 1 then match { 0 => 0, 1 => 1 } else _ => 9;",
    ] {
        assert_problems(source, &[]);
    }
    assert_problems(
        "const f: ∀(n: Nat) where n > 0. U(n) -> U8 := match { 0 => 0, 1 => 1 };",
        &[("nothing covers `2`", "match")],
    );
    assert_problems(
        "const f: ∀(n: Nat) where n == 1. U(n) -> U8 := match { 0 => 0, 1 => 1, _ => 2 };",
        &[("earlier patterns already cover this one", "_")],
    );
}

#[test]
fn conditions_can_only_ask_for_classes() {
    let message = "a condition about classes can only ask for them, as in `T is Eq && T is Num`";
    for condition in [
        "!(T is Eq)",
        "T is Eq || T is Num",
        "(T is Eq) == true",
        "if T is Eq then true else false",
    ] {
        // Uses cause no further problems.
        for source in [
            "const f: ∀T where ({}). T -> U8 := _ => 1; const a: U8 := f(5);",
            "const f: ∀T where T is Ord && ({}). T -> U8 := _ => 1; const a: U8 := f(());",
            "class Size: (T: $) where ({}) -> $ := T => (size: T);
            instance Size(U8) := (size := 1); const a: U8 := U8::size;",
            "type Box: $ -> $ := T => (value: T);
            instance ∀T where ({}). Eq(Box(T)) := ((==) := _ => _ => true);",
        ] {
            assert_problems(&source.replace("{}", condition), &[(message, condition)]);
        }
    }
    assert_problems(
        "const f: ∀(n: Nat) where n > 0 || U(n) is Eq. U(n) -> U8 := _ => 1;",
        &[(message, "n > 0 || U(n) is Eq")],
    );
    for source in [
        // The resolver reports the name.
        "const f: ∀T where !(T is missing). T -> U8 := _ => 1;",
        "const f: ∀T where (T is Eq && (T is Num)). T -> U8 := _ => 1;",
        "const f: ∀(n: Nat) where n > 0 && U(n) is Eq. U(n) -> U8 := _ => 1;",
        "const Byte := (n: U8) where !(U8 is Monoid) || n > 1; class Monoid: $ -> $ := T => (empty: T);",
    ] {
        assert_problems(source, &[]);
    }
}

#[test]
fn results_can_depend_on_an_argument() {
    let zero = "const zero_of: (n: Nat) -> U(n) := _ => 0;";
    for source in [
        "const a: U3 := zero_of(3); const b: U5 := zero_of(2 + 3); const f := zero_of; const c: U3 := f(3);",
        "const f: (m: Nat) -> U(m) -> U(m) := m => x => { let a: U(m) := zero_of(m); a }; const a: U8 := f(8)(5);",
        "const f: (n: Nat) -> U(n + 1) := n => { let a: U(1 + n) := 0; a }; const a: U9 := f(8);
        const g: (m: Nat) -> U(m + 2) := m => f(m + 1); const h: (n: Nat) -> U(2 * n) := n => zero_of(n + n);",
        "const wide: ∀(n: Nat). U(n) -> U(n + 1) := x => 0; const a: U9 := wide(wide(U7::from(3)));",
        "const f: (n: Nat) -> U(n) := match { 0 => 0, 1 => 1, n => 0 };",
        "const f: (a: Nat) × (b: Nat) -> U(a + b) := (a := a, b := b) => 0; const x: U7 := f((a := 3, b := 4));",
        "const f: (wide: Bool) -> U(if wide then 24 else 8) := _ => 0; const a: U8 := f(false);",
        "const f: ((n: Nat) -> U(n)) -> U3 := f => f(3); const a := f(zero_of); const b := f(n => 0);",
        "const f: (n: Nat) -> U(n) := n => { let m := n + 1; let a: U(m) := 0; let w := 5; let b: U(w) := 31; 0 };",
        // Types are values too.
        "const same: (T: $) -> T -> T := T => x => x; const a: U8 := same(U8)(5);",
        "const Pair := (n: Nat) => (a: U(n)) × (b: U(n)); type Box: Nat -> $ := n => (value: U(n));
        const make: (n: Nat) -> Box(n) := n => Box::new((value := zero_of(n))); const b: Box(3) := make(3);
        const join: (a: Nat) -> (b: Nat) -> Box(a) -> Box(b) -> Box(a + b) := a => b => _ => _ => Box::new((value := 0));
        const c: Box(6) := join(3)(3)(b)(b); const d: (n: Nat) -> Box(2 * n) := n => join(n)(n)(make(n))(make(n));",
    ] {
        assert_problems(&format!("{zero} {source}"), &[]);
    }
    assert_eq!(last_type(zero), "(n: Nat) -> U(n)");
    for (source, problem) in [
        (
            "const a: U4 := zero_of(3);",
            ("expected `U4`, found `U3`", "zero_of(3)"),
        ),
        (
            "const f: (n: Nat) -> U(n) := n => { let a: U(n + 1) := 0; a };",
            ("expected `U(n)`, found `U(n + 1)`", "a"),
        ),
        (
            "const f: Nat -> U8 := zero_of;",
            ("expected `Nat -> U8`, found `(n: Nat) -> U(n)`", "zero_of"),
        ),
    ] {
        assert_problems(&format!("{zero} {source}"), &[problem]);
    }
}

#[test]
fn parts_can_depend_on_earlier_ones() {
    let vec = "type Vec := (n: Nat) × (v: U(n)); const three: Vec := Vec::new((n := 3, v := 7));";
    for source in [
        "const p: (n: Nat) × U(n) := (n := 3, 7); const a: U3 := p.1; const c: U3 := { let (n := k, w) := p; w };",
        "const a: U3 := three.v; const len: Vec -> Nat := v => v.n; const b := len(three);",
        // Every call has to know the layout of its argument, so the function does as well.
        "const f: Vec -> U8 := v => { let w: U(v.n) := v.v; let k := v; 0 };
        const g: Vec -> U8 := Vec::new((n := n, v := v)) => { let w: U(n) := v; 0 }; const a := (f(three), g(three));",
        "const f: (v: Vec) -> U(v.n) := v => v.v; const a: U3 := f(three);",
        // Only the width is known here, and not the number.
        "const wrap: U3 -> Vec := x => Vec::new((n := 3, v := x)); const f: U3 -> U3 := x => wrap(x).v;
        const g: U3 -> U3 := x => { let Vec::new((n := n, v := w)) := wrap(x); w };",
        "const f: Option(Vec) -> U8 := match { Option::none() => 0, Option::some(v) => { let w: U(v.n) := v.v; 1 } };
        const a := f(Option::some(three));",
        "const p: (n: Nat) × ((m: Nat) × U(n + m)) := (n := 3, (m := 4, 100)); const a: U7 := p.1.1;",
        "const any: (T: $) × T := (T := U8, 5); const a: U8 := any.1;",
        "const f: (n: Nat) × (m: U(n)) -> U(n) := (n := n, m := m) => m; const a: U3 := f((n := 3, m := 2));",
    ] {
        assert_problems(&format!("{vec} {source}"), &[]);
    }
    let run_time = |name: &str| {
        format!("this type needs the value of `{name}`, which is only known at run time")
    };
    for (source, message, place) in [
        (
            "const p: (n: Nat) × U(n) := (n := 3, 8);",
            "this number doesn't fit in `U3`".to_owned(),
            "8",
        ),
        (
            "const f: Vec -> U3 := v => v.v;",
            "expected `U3`, found `U(v.0)`".to_owned(),
            "v.v",
        ),
        (
            "const f: Vec -> Vec -> U8 := a => b => { let x: U(a.n) := b.v; 0 };",
            "expected `U(a.0)`, found `U(b.0)`".to_owned(),
            "b.v",
        ),
        (
            "const f: Nat -> Vec := n => Vec::new((n := n, v := 0));",
            run_time("n"),
            "0",
        ),
        (
            "const f: IO(Vec) -> IO(Unit) := r => @{ let v <- r; };",
            run_time("v"),
            "v",
        ),
        (
            "const f: IO(Vec) -> IO(Unit) := r => r >>= (v => @{ });",
            run_time("r"),
            "r",
        ),
        (
            "const f: IO(Vec) -> IO(Unit) := r => @{ let _ <- r; };",
            "this type needs a value that is only known at run time".to_owned(),
            "_",
        ),
        (
            "const pick: Bool -> Vec := b => if b then three else Vec::new((n := 4, v := 0));
            const f: Bool -> U8 := b => { let v := pick(b); 0 };",
            run_time("b"),
            "pick(b)",
        ),
        (
            "const f: Bool -> Nat := b => (if b then three else Vec::new((n := 4, v := 0))).n;",
            run_time("b"),
            "if b then three else Vec::new((n := 4, v := 0))",
        ),
        // Something generic would use one layout for every `T`.
        (
            "const same: ∀T. T -> T := x => x; const v := same(three);",
            "the values of `Vec` have different sizes, so generic code can't use them".to_owned(),
            "same",
        ),
        (
            "const same: (T: $) -> T -> T := T => x => x; const v := same(Vec)(three);",
            "the values of `Vec` have different sizes, so generic code can't use them".to_owned(),
            "(Vec)",
        ),
        (
            "const same: ∀T. T -> T := x => x; const v: Option(Vec) -> Option(Vec) := same;",
            "the values of `Option(Vec)` have different sizes, so generic code can't use them"
                .to_owned(),
            "same",
        ),
    ] {
        let source = format!("{vec} {source}");
        let found = problems(&source);
        assert_eq!(found[0], (message, place), "{source}: {found:?}");
    }
}

#[test]
fn types_only_use_what_is_known_when_compiling() {
    let zero = "const zero_of: (n: Nat) -> U(n) := _ => 0;";
    let message = "this type needs the value of `m`, which is only known at run time";
    for (source, place) in [
        (
            "const f: Nat -> U8 := m => { let a := zero_of(m); 3 };",
            "m",
        ),
        (
            "const f: Nat -> U8 := m => { let a: U(m) := 0; 3 };",
            "U(m)",
        ),
        ("const f := (m: Nat) => { let a: U(m) := 0; a };", "U(m)"),
        (
            "const f: Nat -> U8 := m => { let k := m + 1; let a: Option(U(k)) := Option::none(); 3 };",
            "Option(U(k))",
        ),
        (
            "const f: IO(Nat) -> IO(Unit) := read => @{ let m <- read; let _ := zero_of(m); };",
            "m",
        ),
        (
            "const f: U8 -> Bool := m => U(Nat::from(m))::wrapping_from(5) == 0;",
            "U(Nat::from(m))",
        ),
        // Only the argument that the type depends on has to be known.
        (
            "const f: (n: Nat) -> Nat -> U(n) := n => m => { let a := zero_of(m); 0 };",
            "m",
        ),
    ] {
        let source = format!("{zero} {source}");
        let found = problems(&source);
        assert_eq!(found[0], (message.to_owned(), place), "{source}: {found:?}");
    }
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
            ("expected `Int`, found `U24`", "a"),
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

/// The value of a constant expression, as the width of an integer type.
#[track_caller]
fn assert_computes(ty: &str, expression: &str, expected: &str) {
    // A number is only equal to itself, so a wrong width is a mismatch.
    let source = format!(
        "const number: {ty} := {expression};
        const Holds: {ty} -> $ := n => if n == {expected} then U8 else U9;
        const f: U8 -> Holds(number) := x => x;"
    );
    assert_problems(&source, &[]);
}

#[test]
fn operators_need_operands_of_one_type() {
    assert_eq!(
        last_type("const add := (x: U24) => (y: U24) => x + y * 2;"),
        "U24 -> U24 -> U24"
    );
    assert_eq!(
        last_type("const less := (x: I8) => (y: I8) => -1 < x && x <= y;"),
        "I8 -> I8 -> Bool"
    );
    assert_eq!(
        last_type("const add: U24 -> U24 -> U24 := (+);"),
        "U24 -> U24 -> U24"
    );
    assert_eq!(
        last_type("const same: &U24 -> &U24 -> Bool := (==);"),
        "&U24 -> &U24 -> Bool"
    );
    assert_problems(
        "const f := (x: U8) => (y: U24) => x + y;",
        &[("expected `U8`, found `U24`", "y")],
    );
    assert_problems(
        "const f := (x: Unit) => x + x; const g := (x: U24 -> U24) => x == x;",
        &[
            ("`Unit` has no instance of `Add`", "x + x"),
            ("`U24 -> U24` has no instance of `Eq`", "x == x"),
        ],
    );
    assert_problems(
        "const f := (x: U24) => !x;",
        &[("expected `Bool`, found `U24`", "x")],
    );
}

#[test]
fn only_signed_types_have_negative_numbers() {
    assert_eq!(last_type("const low: I8 := -128;"), "I8");
    assert_eq!(last_type("const low: I8 := -0x80;"), "I8");
    assert_problems(
        "const a: I8 := - 128; const b: I8 := -(128);",
        &[
            ("this number doesn't fit in `I8`", "128"),
            ("this number doesn't fit in `I8`", "128"),
        ],
    );
    assert_problems(
        "const a: I8 := -129; const b: U24 := -1; const c := (n: U24) => -n; const d: Nat := -1;",
        &[
            ("this number doesn't fit in `I8`", "-129"),
            ("this number doesn't fit in `U24`", "-1"),
            ("`U24` has no negative numbers", "-n"),
            ("this doesn't meet the condition of `Nat`", "-1"),
        ],
    );
}

#[test]
fn operators_are_computed() {
    for (ty, expression, expected) in [
        ("U8", "250 + 10", "4"),
        ("U8", "0 - 1", "255"),
        ("I8", "127 + 1", "-128"),
        ("I8", "-2 ** 2", "4"),
        ("I8", "- 2 ** 2", "-4"),
        ("I8", "{ let n: I8 := 2; -n ** 2 }", "-4"),
        ("I8", "-0x1F", "-31"),
        ("I8", "-128 - 1", "127"),
        ("U8", "16 * 16", "0"),
        ("U8", "3 ** 7", "139"),
        ("Nat", "2 ** 100", "1267650600228229401496703205376"),
        ("Int", "2 - 2 ** 100", "-1267650600228229401496703205374"),
        ("Int", "-7 / 2 * ~3", "12"),
        ("Int", "-1 >> 5", "-1"),
        ("Int", "Int::from(200) - 201 + 1", "0"),
        ("U8", "~1", "254"),
        ("I8", "~1", "-2"),
        ("U8", "129 << 1", "2"),
        ("U8", "1 << 200", "0"),
        ("I8", "-3 >> 1", "-2"),
        ("U8", "12 & 10 | 1 ^ 1", "8"),
        ("Bool", "1 < 2 && 2 < 2 || !(3 == 3)", "0"),
        ("Bool", "1 < 2 < 3", "1"),
        ("U8", "(+)(2)(3)", "5"),
        ("U8", "{ let a := 2; let f := n => n * a; f(4) + a }", "10"),
        ("U8", "if 1 == 2 then 3 else 4", "4"),
        ("U8", "3 if 1 == 1 else 4", "3"),
    ] {
        assert_computes(ty, expression, expected);
    }
}

#[test]
fn claims_are_boolean() {
    assert_problems(
        "const f: U8 -> U8 := n => { claim n; n };
        const g: U8 -> U8 := n => { claim n < 5; n };",
        &[
            ("expected `Bool`, found `U8`", "n"),
            ("this claim can't be proven", "n < 5"),
        ],
    );
}

#[test]
fn conditionals_have_one_type() {
    assert_eq!(
        last_type("const max: U24 -> U24 -> U24 := a => b => a if a > b else b;"),
        "U24 -> U24 -> U24"
    );
    assert_eq!(
        last_type("const Pick := (b: Bool) => if b then U8 else U24;"),
        "Bool -> $"
    );
    assert_problems(
        "const f := (n: U24) => if n then n else ();
        const g := (b: Bool) => if b then 1;",
        &[
            ("expected `Bool`, found `U24`", "n"),
            ("expected `U24`, found `Unit`", "()"),
            (
                "this `if` needs an `else`, since it has to have a value",
                "if b then 1",
            ),
        ],
    );
}

#[test]
fn recursion_can_be_computed() {
    let source = "const count: U24 -> U24 := n => if n == 0 then 0 else count(n - 1);
        const Tower: U24 -> $ := n => if n == 0 then U8 else Tower(n - 1) -> U8;";
    assert_problems(
        &format!("{source} const f: Tower(2) := (x: U8 -> U8) => x(1);"),
        &[],
    );
    assert_problems(
        &format!("{source} const f: Tower(0 - 1) := 1;"),
        &[(
            "computing this at compile time takes too many steps",
            "Tower(0 - 1)",
        )],
    );
}

#[test]
fn blocks_have_the_type_of_their_end() {
    assert_eq!(last_type("const a := { let b: U8 := 1; b };"), "U8");
    assert_eq!(last_type("const a := { let b := 1; };"), "Unit");
    assert_eq!(
        last_type("const a := { let Small := U3; let b: Small := 7; b };"),
        "U3"
    );
    // A later use decides the type of `b`.
    assert_eq!(
        last_type("const a := (f: U8 -> U8) => { let b := 1; let c := f(b); b };"),
        "(U8 -> U8) -> U8"
    );
    assert_eq!(
        last_type("const a := { let b: U8 := 1; let _ := b + 1; b };"),
        "U8"
    );
    assert_problems(
        "const f := (x: U8) => { type A := U8; type B := U8; let g: A -> A := a => a;
        let h: B -> A := g; x };",
        &[("expected `B -> A`, found `A -> A`", "g")],
    );
    assert_problems(
        "const f: U8 := { let g := x => x; 5 };",
        &[(
            "nothing decides the type of this, so it must be stated",
            "x",
        )],
    );
}

#[test]
fn divisors_must_not_be_zero() {
    let zero = "this divides by zero";
    let possible = "this could divide by zero";
    assert_eq!(
        last_type("const f := (n: U24) => n / 2 + n % 3;"),
        "U24 -> U24"
    );
    assert_eq!(
        last_type("const f := (n: U24) => { let d := 1 + 1; n / d };"),
        "U24 -> U24"
    );
    for (function, problem) in [
        ("n => n / 0", (zero, "n / 0")),
        ("n => n % (2 - 2)", (zero, "n % (2 - 2)")),
        // The divisor wraps around to zero.
        ("n => n / (128 + 128)", (zero, "n / (128 + 128)")),
        ("n => { let d := 0; n / d }", (zero, "n / d")),
        ("n => 100 / n", (possible, "100 / n")),
        ("(/)(1)", (possible, "(/)")),
        ("n => (/)(1)(n)", (possible, "(/)")),
        ("n => (/)(n)(0)", (zero, "(/)")),
        ("n => n / f(1)", (possible, "n / f(1)")),
        ("n => n / forever(1)", (possible, "n / forever(1)")),
    ] {
        let source = format!(
            "const forever: U8 -> U8 := n => forever(n + 1); const f: U8 -> U8 := {function};"
        );
        assert_problems(&source, &[problem]);
    }
    // The error in the divisor is the only one.
    assert_problems("const n: U8 := 1 / (1 / 0);", &[(zero, "1 / 0")]);
}

#[test]
fn division_rounds_toward_zero() {
    for (ty, expression, expected) in [
        ("U8", "200 / 7", "28"),
        ("U8", "200 % 7", "4"),
        ("I8", "-7 / 2", "-3"),
        ("I8", "-7 % 2", "-1"),
        ("I8", "7 % -2", "1"),
        ("I8", "-128 / -1", "-128"),
        ("I8", "-128 % -1", "0"),
        (
            "Nat",
            "1_000_000_000_000_000_000_000 / 3",
            "333_333_333_333_333_333_333",
        ),
    ] {
        assert_computes(ty, expression, expected);
    }
}

#[test]
fn int_has_every_whole_number() {
    let sources = [
        "const low: Int := -5; const f := (n: Int) => -n - 1;",
        "const f := () => { let n := 5; let below := 2 - 3; Int::from(U8::from(n)) + below };",
        "const f: ∀T where T is Num. T -> T := x => x + T::one; const a: Int := f(-1);",
        "const f: Int -> Bool := match { 0 => true, -1 => true, _ => false };",
    ];
    for source in sources {
        assert_problems(source, &[]);
    }
    let found = names("const f: Unit -> Unit := _ => { let n := 5; };");
    assert!(found.contains(&"n: Int".to_owned()), "{found:?}");
    assert_problems(
        "const f: Int -> Nat := n => n; const g: Int -> U8 := U8::from; const h: Int -> Int := n => n / 0;",
        &[
            ("this might not meet the condition of `Nat`", "n"),
            ("this number might not fit in `U8`", "U8::from"),
            ("this divides by zero", "n / 0"),
        ],
    );
}

#[test]
fn nat_is_never_negative() {
    assert_computes("Nat", "5 - 5", "0");
    let unmet = "this doesn't meet the condition of `Nat`";
    let maybe = "this might not meet the condition of `Nat`";
    for (source, problem) in [
        ("const n: Nat := 2 - 3;", (unmet, "2 - 3")),
        ("const f: Nat -> Nat := n => n - 1;", (maybe, "n - 1")),
        ("const a: U(-1) := 0;", (unmet, "-1")),
        ("const f := (n: Int) => Nat::from(n);", (maybe, "n")),
    ] {
        assert_problems(source, &[problem]);
    }
    for source in [
        // The result of a subtraction is an `Int`.
        "const f: Nat -> Int := n => n - 1;",
        "const f: Nat -> Nat ~> Nat := a => b => a * b; const g: Nat -> Nat ~> Nat := a => b => a | b;",
        "const f: Nat -> Nat ~> Nat := a => b => a >> b; const g: Nat -> Nat ~> Nat := a => b => a ** b;",
        "const f: Nat -> (b: Nat) where b != 0 ~> Nat := a => b => a / b + 1;",
        "const f: Nat -> (b: Nat) where b != 0 ~> Nat := a => b => a % b; const g: Nat -> Nat := n => n / 2;",
        "const a: U(Int::from(3)) := 7;",
        // Widths always use the standard one.
        "const Nat := U8; const a: Nat := 255; const b: U(300) := 7;",
    ] {
        assert_problems(source, &[]);
    }
    assert_computes("U8", "2 - 3", "255");
}

#[test]
fn integers_can_be_converted() {
    for (declaration, ty) in [
        ("U24::from(5)", "U24"),
        ("(n: U8) => U24::from(n)", "U8 -> U24"),
        ("(n: U8) => I9::from(n)", "U8 -> I9"),
        ("(n: I8) => I8::from(n)", "I8 -> I8"),
        ("(n: U8) => Nat::from(n)", "U8 -> Int"),
        ("(n: I8) => Int::from(n)", "I8 -> Int"),
        ("(n: Nat) => Int::from(n)", "Nat -> Int"),
        ("(n: Int) => Nat::checked_from(n)", "Int -> Option(Nat)"),
        ("(n: U24) => U8::wrapping_from(n)", "U24 -> U8"),
        ("(n: I8) => U8::checked_from(n)", "I8 -> Option(U8)"),
        ("(n: I8) => Bool::wrapping_from(n)", "I8 -> Bool"),
        ("(n: I8) => Nat::checked_from(n)", "I8 -> Option(Nat)"),
    ] {
        assert_eq!(last_type(&format!("const f := {declaration};")), ty);
    }
    let widen = "const widen: U8 -> U24 := U24::from;";
    assert_eq!(last_type(widen), "U8 -> U24");
    for (ty, expression, expected) in [
        ("U8", "U8::from(255)", "255"),
        ("U8", "U8::wrapping_from(300)", "44"),
        ("U8", "{ let n: I8 := -1; U8::wrapping_from(n) }", "255"),
        ("I8", "{ let n: U8 := 200; I8::wrapping_from(n) }", "-56"),
        ("U8", "{ let n: U24 := 200; U8::from(n) + 100 }", "44"),
        ("U8", "(U8::from)(7)", "7"),
        (
            "U8",
            "match { Option::none() => 0, Option::some(n) => n }(U8::checked_from(255))",
            "255",
        ),
        (
            "U8",
            "match { Option::none() => 0, Option::some(n) => n }(U8::checked_from(256))",
            "0",
        ),
    ] {
        assert_computes(ty, expression, expected);
    }
}

#[test]
fn conversions_must_fit() {
    let range = "this number doesn't fit in `U8`";
    let possible = "this number might not fit in `U8`";
    for (function, problem) in [
        ("U8::from(256)", (range, "256")),
        ("{ let n: I8 := -1; U8::from(n) }", (range, "n")),
        ("(n: U24) => U8::from(n)", (possible, "n")),
        ("(n: I8) => U8::from(n)", (possible, "n")),
        (
            "{ let f: U24 -> U8 := U8::from; f }",
            (possible, "U8::from"),
        ),
        (
            "U8::from(())",
            ("only integers can be converted, not `Unit`", "U8::from"),
        ),
        (
            "Nat::wrapping_from(1)",
            ("`Int` has no `wrapping_from`", "wrapping_from"),
        ),
        ("U8::largest", ("`U8` has no `largest`", "largest")),
        (
            "x => U8::wrapping_from(x)",
            (
                "nothing decides the type of this, so it must be stated",
                "x",
            ),
        ),
    ] {
        assert_problems(&format!("const f := {function};"), &[problem]);
    }
    // A new type isn't an integer, even if it contains one.
    assert_problems(
        "type Meters := U24; const m := Meters::from(5);",
        &[("`Meters` has no `from`", "from")],
    );
}

#[test]
fn large_results_are_not_computed() {
    let message = "computing this at compile time takes too many steps";
    assert_problems(
        "const big: Nat := 2 ** 2 ** 40; const a: U(big) := 1;",
        &[
            ("the types here aren't checked yet", "2 ** 2 ** 40"),
            (message, "U(big)"),
        ],
    );
    // The width is large, but the number isn't.
    assert_problems("const a: U(2 ** 80) := 7 + 1;", &[]);
}

const SHAPES: &str = "type Point := (x: U24) × (y: U8); type UserId := U24;
    type Maybe: $ -> $ := T => (none: Unit) ⨿ (some: T);
    const Either := U24 ⨿ Bool; type Meters := (length: U24);
    const start := Point::new(x := 1, y := 2);";

#[test]
fn tuples_make_products() {
    assert_eq!(last_type("const a: U24 × Bool := (1, 0);"), "U24 × Bool");
    assert_eq!(
        last_type("const a := (U8::from(1), (x := (), Y := U8));"),
        "U8 × ((x: Unit) × (Y: $))"
    );
    assert_eq!(
        last_type("const a: (value: U24) := (value := 5);"),
        "(value: U24)"
    );
    assert_problems(
        "const a: U24 × Bool := (1, 0, 1); const b: (x: U24) × (y: U24) := (y := 1, x := 2);
        const c: U24 × Bool := (1, 5); const d := (a := (), a := ());",
        &[
            ("expected `U24 × Bool`, found `_ × _ × _`", "(1, 0, 1)"),
            (
                "expected `(x: U24) × (y: U24)`, found `(y: _) × (x: _)`",
                "(y := 1, x := 2)",
            ),
            ("this number doesn't fit in `Bool`", "5"),
            ("another part already has this name", "a"),
        ],
    );
}

#[test]
fn parts_have_names_and_positions() {
    for (expression, expected) in [
        ("start", "Point"),
        ("start.x", "U24"),
        ("start.1", "U8"),
        ("((1, start), 2).0.1.y", "U8"),
        ("Meters::new(length := 5).length", "U24"),
    ] {
        assert_eq!(
            last_type(&format!("{SHAPES} const a := {expression};")),
            expected
        );
    }
    assert_problems(
        &format!(
            "{SHAPES} const a := start.z; const b := start.2; const c := limit.x;
            const limit: U24 := 1; const d := p => p.x;"
        ),
        &[
            ("`Point` has no `z`", "z"),
            ("`Point` has no `2`", "2"),
            ("`U24` has no `x`", "x"),
            (
                "nothing decides the type of this, so it must be stated",
                "p",
            ),
        ],
    );
}

#[test]
fn types_have_functions_that_make_them() {
    for (expression, expected) in [
        ("UserId::new", "U24 -> UserId"),
        ("Maybe::some(start)", "Maybe(Point)"),
        ("Maybe(U8)::none()", "Maybe(U8)"),
        ("Either::1(0)", "U24 ⨿ Bool"),
    ] {
        assert_eq!(
            last_type(&format!("{SHAPES} const a := {expression};")),
            expected
        );
    }
    assert_eq!(
        last_type(&format!("{SHAPES} const a: Maybe(U8) := Maybe::none();")),
        "Maybe(U8)"
    );
    assert_problems(
        &format!(
            "{SHAPES} const a := Maybe::none(); const b := Either::new(1); const c := Maybe::0();
            const d := Point::new(1, 2); const e := start::x; type F := (new: Unit) ⨿ (old: Unit);"
        ),
        &[
            (
                "nothing decides the type of this, so it must be stated",
                "Maybe",
            ),
            ("`U24 ⨿ Bool` has no `new`", "new"),
            ("`Maybe(_)` has no `0`", "0"),
            ("expected `(x: U24) × (y: U8)`, found `_ × _`", "(1, 2)"),
            ("expected a type, found a value of type `Point`", "start"),
            (
                "a case can't be called `new`, since every `type` has that already",
                "new",
            ),
        ],
    );
}

#[test]
fn patterns_take_values_apart() {
    for (function, expected) in [
        ("(p: U24 × U8) => { let (a, b) := p; b }", "U24 × U8 -> U8"),
        ("Point::new(x := a, y := _) => a", "Point -> U24"),
        ("UserId::new(number) => number", "UserId -> U24"),
        (
            "match { Maybe::none() => 0, Maybe::some(Point::new(x := x, y := y)) => y }",
            "Maybe(Point) -> U8",
        ),
        (
            "(m: Meters) => { let Meters::new(length := l) := m; l }",
            "Meters -> U24",
        ),
    ] {
        assert_eq!(
            last_type(&format!("{SHAPES} const f := {function};")),
            expected
        );
    }
    assert_problems(
        &format!(
            "{SHAPES} const f: U24 -> U24 := (a, b) => a;
            const g: Point -> U24 := UserId::new(n) => n;
            const h: U24 -> U8 := match {{ 0 => 1, () => 2, 1 => () }};"
        ),
        &[
            ("expected `U24`, found `_ × _`", "(a, b)"),
            ("expected `Point`, found `UserId`", "UserId::new(n)"),
            ("expected `U24`, found `Unit`", "()"),
            ("expected `U8`, found `Unit`", "()"),
        ],
    );
}

#[test]
fn products_and_sums_are_computed() {
    for (expression, expected) in [
        ("start.y", "2"),
        ("{ let (a, (b, _)) := (3, (4, 5)); a * b }", "12"),
        ("{ let Point::new(x := _, y := b) := start; b }", "2"),
        ("match { 0 => 1, 7 => 8, n => n }(7)", "8"),
        (
            "match { Maybe::none() => 0, Maybe::some(n) => n }(Maybe::some(9))",
            "9",
        ),
        (
            "match { Either::0(_) => 1, Either::1(_) => 2 }(Either::1(0))",
            "2",
        ),
        ("(match { (0, b) => b, (a, _) => a })((0, 6))", "6"),
    ] {
        let source = format!(
            "{SHAPES} const number: U8 := {expression};
            const Holds: U8 -> $ := n => if n == {expected} then U8 else U9;
            const f: U8 -> Holds(number) := x => x;"
        );
        assert_problems(&source, &[]);
    }
}

#[test]
fn types_can_contain_themselves() {
    let list = "type List := (end: Unit) ⨿ (item: U24 × Box(List));
        const sum: List -> U24 := match { List::end() => 0, List::item(n, Box::new(rest)) => n + sum(rest) };";
    assert_eq!(
        last_type(&format!(
            "{list} const total := sum(List::item(1, Box::new(List::end())));"
        )),
        "U24"
    );
    assert_problems(
        "type Never := Box(Never); const f := (n: Never) => n.x;",
        &[("`Never` has no `x`", "x")],
    );
}

#[test]
fn types_contain_themselves_only_in_a_box() {
    let mix = "const Mix: $ -> $ -> $ := A => B => A × Box(B); const Half := Mix(U8);";
    for source in [
        "type A := (x: Unit) ⨿ (y: U8 × Box(A));",
        "type A := Option(Box(A));",
        "type A := Box(Option(A));",
        "const Boxed := Box; type A := Option(Boxed(A));",
        "type A := B; type B := U8 × Box(A);",
        "type Fix: ($ -> $) -> $ := F => F(Box(Fix(F)));",
        // Functions and actions have a fixed size too.
        "type Loop := (run: Loop -> U8);",
        "type Stream: $ -> $ := T => IO(T × Stream(T));",
        // These aren't inside themselves.
        "type Wrap: $ -> $ := T => T; const a: Wrap(Wrap(U8)) := Wrap::new(Wrap::new(1));",
        "type Same: $ -> $ := _ => U8; type A := Same(A);",
        &format!("{mix} type A := Option(Mix(U8)(A));"),
        &format!("{mix} type A := Option(Half(A));"),
        // The patterns can take a value out of its box.
        "type List := (end: Unit) ⨿ (item: U8 × Box(List));
         const sum: List -> U8 := match { List::end() => 0, List::item(n, Box::new(rest)) => n + sum(rest) };
         const a: U(Nat::from(sum(List::item(3, Box::new(List::end()))))) := 7;",
        "const f: Box(U8) -> Bool := a => a == Box::new(1) && a < Box::new(2);",
    ] {
        assert_problems(source, &[]);
    }
    let problem = "`A` contains itself, so the inner one must be in a `Box`";
    for source in [
        "type A := (x: Unit) ⨿ (y: U8 × A);",
        "type A := (n: Nat) × (if n == 0 then Unit else A);",
        "type A := Option(A);",
        "type A := (a: A) where true;",
        "const Maybe := Option; type A := Maybe(A);",
        "const Pair := U8 × A; type A := Option(Pair);",
        &format!("{mix} type A := Option(Mix(A)(U8));"),
        // Nobody knows what `F` does with it.
        "type A: ($ -> $) -> $ := F => F(A(F));",
        "type P: $ -> $ := T => (x: Unit) ⨿ (y: Q(T));
         type Q: $ -> $ := T => (x: T) ⨿ (y: Box(P(T))); type A := P(A);",
        // This one isn't the library's.
        "type Box: $ -> $ := T => T; type A := Option(Box(A));",
    ] {
        assert_problems(source, &[(problem, "A")]);
    }
    assert_problems(
        "type A := B; type B := U8 × A;",
        &[
            (problem, "A"),
            (
                "`B` contains itself, so the inner one must be in a `Box`",
                "B",
            ),
        ],
    );
}

#[test]
fn patterns_must_cover_every_value() {
    for (parameter, pattern, example) in [
        (
            "Maybe(U8)",
            "match { Maybe::some(_) => 0 }",
            "Maybe::none()",
        ),
        (
            "Maybe(U8)",
            "match { Maybe::none() => 0 }",
            "Maybe::some(_)",
        ),
        (
            "Maybe(U8)",
            "match { Maybe::none() => 0, Maybe::some(0) => 0 }",
            "Maybe::some(1)",
        ),
        ("Bool", "match { 0 => 0 }", "1"),
        ("U24", "match { 0 => 0, 1 => 0, 3 => 0 }", "2"),
        ("I2", "match { 0 => 0, 1 => 0, -1 => 0 }", "-2"),
        (
            "Bool × Bool",
            "match { (0, _) => 0, (_, 0) => 0 }",
            "(1, 1)",
        ),
        (
            "Point",
            "match { Point::new(x := 0, y := _) => 0 }",
            "Point::new(x := 1, y := _)",
        ),
        (
            "U24 ⨿ Bool",
            "match { Either::1(_) => 0 }",
            "(U24 ⨿ Bool)::0(_)",
        ),
        (
            "Maybe(Maybe(Bool))",
            "match { Maybe::none() => 0, Maybe::some(Maybe::some(0)) => 0 }",
            "Maybe::some(Maybe::some(1))",
        ),
        ("U8", "match {}", "_"),
        ("U8", "7 => 0", "0"),
        ("Maybe(U8)", "Maybe::some(_) => 0", "Maybe::none()"),
        (
            "Maybe(U8)",
            "m => { let Maybe::some(n) := m; n }",
            "Maybe::none()",
        ),
    ] {
        let source = format!("{SHAPES} const f: {parameter} -> U8 := {pattern};");
        let found = problems(&source);
        let messages: Vec<_> = found.iter().map(|(message, _)| message.as_str()).collect();
        assert_eq!(
            messages,
            [format!("nothing covers `{example}`")],
            "{pattern}"
        );
    }
}

#[test]
fn patterns_can_cover_every_value_together() {
    for (parameter, function) in [
        ("Bool", "match { 1 => 0, 0 => 1 }"),
        ("I2", "match { 0 => 0, 1 => 0, -1 => 0, -2 => 0 }"),
        ("Unit", "match { () => 0 }"),
        ("Point", "Point::new(x := _, y := y) => y"),
        ("Maybe(U8)", "match { Maybe::new(_) => 1 }"),
        (
            "Maybe(U8)",
            "match { Maybe::some(0) => 1, Maybe::some(_) => 2, Maybe::none() => 3 }",
        ),
        (
            "Bool × Bool",
            "match { (0, _) => 0, (_, 0) => 0, (1, 1) => 0 }",
        ),
    ] {
        let source = format!("{SHAPES} const f: {parameter} -> U8 := {function};");
        let found = problems(&source);
        let errors: Vec<_> = found
            .iter()
            .filter(|(message, _)| message.starts_with("nothing covers"))
            .collect();
        assert!(errors.is_empty(), "{function}: {errors:?}");
    }
}

#[test]
fn closures_that_are_never_called_are_a_warning() {
    let message = "earlier patterns already cover this one";
    for (parameter, function, unreachable) in [
        ("U8", "match { 0 => 0, n => n, 1 => 1 }", "1"),
        ("U8", "match { 0 => 0, 0 => 1, _ => 2 }", "0"),
        ("Bool", "match { 0 => 0, 1 => 1, _ => 2 }", "_"),
        (
            "Bool × Bool",
            "match { (0, _) => 0, (_, 1) => 0, (0, 1) => 1, _ => 2 }",
            "(0, 1)",
        ),
        (
            "Maybe(U8)",
            "match { Maybe::some(_) => 0, Maybe::some(1) => 1, _ => 2 }",
            "Maybe::some(1)",
        ),
    ] {
        let source = format!("{SHAPES} const f: {parameter} -> U8 := {function};");
        assert_eq!(
            problems(&source),
            [(message.to_owned(), unreachable)],
            "{function}"
        );
    }
}

#[test]
fn long_matches_are_quick() {
    let count = 10_000_u32;
    let cases: Vec<_> = (0..count).map(|number| format!("{number} => 0,")).collect();
    let cases = cases.concat();
    let source = format!("const f: U24 -> U8 := match {{ {cases} }};");
    assert_eq!(problems(&source)[0].0, format!("nothing covers `{count}`"));
    assert_eq!(
        problems(&format!(
            "const f: U24 -> U8 := match {{ {cases} _ => 1 }};"
        )),
        []
    );
    // The search has a limit, since every pair of numbers could matter here.
    let pairs: Vec<_> = (0..3_000_u32)
        .map(|number| format!("({number}, _) => 0, (_, {number}) => 0,"))
        .collect();
    let pairs = pairs.concat();
    let source = format!("const f: U24 × U24 -> U8 := match {{ {pairs} }};");
    assert_eq!(problems(&source).len(), 1);
}

#[test]
fn generic_functions_pick_a_type_at_each_use() {
    let source = "const identity: ∀T. T -> T := x => x;
        const twice: ∀T. (T -> T) -> T -> T := f => x => f(f(x));
        const pair: ∀A. ∀B. A -> B ~> A × B := a => b => (a, b);
        const swap: ∀A. ∀B. A × B -> B × A := (a, b) => (b, a);
        const double: ∀(n: Nat). U(n) -> U(n) := x => x + x;
        const or_else: ∀T. T -> Option(T) ~> T := other => match {
            Option::none() => other,
            Option::some(x) => x,
        };";
    for (value, ty) in [
        ("identity(U8::from(1))", "U8"),
        ("identity(identity)(U8::from(1))", "U8"),
        ("twice((x: U24) => x + 1)", "U24 -> U24"),
        ("twice(identity)(U8::from(5))", "U8"),
        ("pair(U8::from(1))(())", "U8 × Unit"),
        ("swap((U8::from(1), ()))", "Unit × U8"),
        ("double(U24::from(5))", "U24"),
        ("or_else(U3::from(1))(Option::none())", "U3"),
        (
            "{ let f: ∀T. T -> T := x => x; (f(U8::from(1)), f(())) }",
            "U8 × Unit",
        ),
        ("(x: U8) => identity(x)", "U8 -> U8"),
    ] {
        assert_eq!(
            last_type(&format!("{source} const a := {value};")),
            ty,
            "{value}"
        );
    }
    for declaration in [
        "const a: U8 -> U8 := identity;",
        "const a: ∀T. T -> T := identity;",
        "const a: ∀A. A -> A := x => identity(x);",
        "const a: ∀T. Option(T) -> Option(T) := identity;",
        "const a: ∀(n: Nat). U(n) := 0;",
        "const a: ∀T. T -> T := x => { let y: T := x; y };",
    ] {
        assert_eq!(
            problems(&format!("{source} {declaration}")),
            [],
            "{declaration}"
        );
    }
    assert_computes("U8", "{ let f: ∀T. T -> T := x => x; f(5) }", "5");
}

#[test]
fn generic_values_work_for_every_type() {
    let source = "const identity: ∀T. T -> T := x => x;";
    for (declaration, problem) in [
        (
            "const a: ∀T. T -> T := x => 1;",
            ("expected `T`, found `a number`", "1"),
        ),
        (
            "const a: ∀T. T -> U8 := x => x;",
            ("expected `U8`, found `T`", "x"),
        ),
        (
            "const a: ∀A. ∀B. A -> B := x => x;",
            ("expected `B`, found `A`", "x"),
        ),
        (
            "const a: ∀T. T -> U8 := (x: U8) => x;",
            ("expected `T`, found `U8`", "U8"),
        ),
        (
            "const a: ∀T. T -> T := x => x + x;",
            ("`T` has no instance of `Add`", "x + x"),
        ),
        (
            "const a: ∀T. U8 := 1;",
            (
                "nothing after the dot uses this, so no use could decide it",
                "T",
            ),
        ),
        (
            "const a := identity;",
            (
                "nothing decides the type of this, so it must be stated",
                "identity",
            ),
        ),
        (
            "const a: U8 := { let f := identity; 1 };",
            (
                "nothing decides the type of this, so it must be stated",
                "identity",
            ),
        ),
        (
            "const a: ∀t. t -> t := x => x;",
            ("this is a type, so it needs a `TitleCase` name", "t"),
        ),
        (
            "const a: ∀T. T -> U8 -> U8 := x => T => T;",
            ("this is a value, so it needs a `snake_case` name", "T"),
        ),
    ] {
        assert_problems(&format!("{source} {declaration}"), &[problem]);
    }
}

#[test]
fn arguments_can_be_generic() {
    let source = "const identity: ∀T. T -> T := x => x;
        const both: (∀T. T -> T) -> U24 × Bool := f => (f(1), f(1));";
    for (value, ty) in [
        ("both", "(∀T. T -> T) -> U24 × Bool"),
        ("both(identity)", "U24 × Bool"),
        ("both(x => x)", "U24 × Bool"),
        (
            "(f: ∀T. T -> Option(T)) => (f(()), f(U8::from(1)))",
            "(∀T. T -> Option(T)) -> Option(Unit) × Option(U8)",
        ),
        (
            "(x: (id: ∀T. T -> T)) => (x.id)(U8::from(1))",
            "((id: ∀T. T -> T)) -> U8",
        ),
        (
            "(x: U8) => ((y: U8 -> ∀T. T -> U8) => y(x)(()))(z => _ => z)",
            "U8 -> U8",
        ),
    ] {
        assert_eq!(
            last_type(&format!("{source} const a := {value};")),
            ty,
            "{value}"
        );
    }
    assert_problems(
        &format!("{source} const a := both((x: U24) => x);"),
        &[("expected `T`, found `U24`", "U24")],
    );
    // What `f` takes was open before `both` asked for every `T`.
    assert_problems(
        &format!(
            "{source} const a: (U8 -> U8) -> U8 := g => {{ let f := x => x; let _ := both(f); 1 }};"
        ),
        &[("expected `T -> T`, found `_ -> _`", "f")],
    );
    let types = "const a: (∀T. T -> T) -> U8 := _ => 1;";
    assert_eq!(
        last_type(&format!("{types} const b: (∀U. U -> U) -> U8 := a;")),
        "(∀U. U -> U) -> U8"
    );
    for other in [
        "∀A. ∀B. A -> B",
        "∀T. T -> U8",
        "U8 -> U8",
        "∀(n: Nat). U(n) -> U(n)",
    ] {
        let source = format!("{types} const b: ({other}) -> U8 := a;");
        let found = problems(&source);
        assert_eq!(found.len(), 1, "{other}: {found:?}");
    }
    // The outer `T` is not the inner one.
    let shadowed = "const a: ∀T. ((∀U. T -> U) -> U8) -> (∀T. T -> T) -> U8 := f => g => f(g);";
    assert_problems(shadowed, &[("expected `T -> U`, found `T -> T`", "g")]);
}

#[test]
fn type_functions_can_be_generic() {
    let source = "const wrap: ∀M. (U8 -> M(U8)) -> M(U8) := f => f(1);
        const map: ∀M. ∀A. ∀B. (M(A) -> (A -> B) -> M(B)) -> M(A) -> (A -> B) -> M(B) := f => f;
        type Pair: $ -> $ -> $ := A => B => A × B;";
    for (value, ty) in [
        ("wrap(Option::some)", "Option(U8)"),
        ("wrap((x: U8) => Pair::new((true, x)))", "Pair(Bool)(U8)"),
        (
            "(act: U8 -> IO(U8)) => wrap(act)",
            "(U8 -> IO(U8)) -> IO(U8)",
        ),
    ] {
        assert_eq!(
            last_type(&format!("{source} const a := {value};")),
            ty,
            "{value}"
        );
    }
    assert_problems(
        &format!("{source} const a := wrap((x: U8) => ());"),
        &[("expected `_(U8)`, found `Unit`", "()")],
    );
}

const CLASSES: &str = "class Zero: $ -> $ := T => (empty: T);
    class Sum: (T: $) where T is Zero -> $ := T => (add: T -> T ~> T);
    class Map: ($ -> $) -> $ := M => (map: ∀A. ∀B. (A -> B) -> M(A) -> M(B));
    class Into: $ -> $ -> $ := A => B => (into: B -> A);
    instance Zero(U8) := (empty := 0);
    instance Sum(U8) := (add := x => y => x + y);
    instance ∀A where A is Zero. ∀B where B is Zero. Zero(A × B) := (empty := (A::empty, B::empty));
    instance ∀A where A is Sum. ∀B where B is Sum. Sum(A × B) := (
        add := (a, b) => (c, d) => (A::add(a)(c), B::add(b)(d))
    );
    instance Map(Option) := (map := f => match {
        Option::none() => Option::none(), Option::some(x) => Option::some(f(x)),
    });
    instance Into(U24)(U8) := (into := U24::from);
    const total: ∀T where T is Sum. T -> T ~> T := x => y => T::add(T::add(x)(y))(T::empty);";

#[test]
fn classes_give_types_members() {
    for (value, ty) in [
        ("U8::empty", "U8"),
        ("(U8 × U8)::empty", "U8 × U8"),
        ("Zero(U8)::empty", "U8"),
        ("total(U8::from(1))(2)", "U8"),
        ("total((U8::from(1), U8::from(2)))", "U8 × U8 ~> U8 × U8"),
        (
            "(total: ∀T where T is Sum. T -> T ~> T) => total(U8::from(1))(2)",
            "(∀T where T is Sum. T -> T ~> T) -> U8",
        ),
        ("Option::map((x: U8) => ())", "Option(U8) -> Option(Unit)"),
        ("Into(U24)(U8)::into(3)", "U24"),
        ("U8 is Zero", "Bool"),
        ("Zero(U8)::empty + 1", "U8"),
    ] {
        assert_eq!(
            last_type(&format!("{CLASSES} const a := {value};")),
            ty,
            "{value}"
        );
    }
    assert_eq!(
        last_type("class Zero: $ -> $ := T => (empty: T);"),
        "$ -> $"
    );
    for declaration in [
        // An alias stands for the class.
        "const Nil := Zero; instance Nil(Unit) := (empty := ()); const a: Unit := Unit::empty;",
        "const a: ∀T where T is Zero && T is Into(U24). T -> U24 := T::into;",
        "const a: ∀M where M is Map. ∀T. M(T) -> M(Unit) := M::map(_ => ());",
        "const a: Zero(U8) := (empty := 5);",
        "const a: U24 := U8::into(3);",
        "class Both: (T: $) where T is Zero && T is Sum -> $ := _ => Unit; instance Both(U8) := ();
        const a: ∀T where T is Both. T ~> T := T::add(T::empty);",
        "const a: ∀T where T is Zero && T is Sum. T -> T ~> T := total;",
        "const a: (∀T where T is Sum. T) -> U8 := x => x; const b: (∀T where T is Zero && T is Sum. T) -> U8 := a;",
    ] {
        let source = format!("{CLASSES} {declaration}");
        assert_eq!(problems(&source), [], "{declaration}");
    }
    // Whether a type has an instance is a number like any other condition.
    assert_eq!(
        last_type(&format!(
            "{CLASSES} const A := U(if (U8 × U8) is Sum then 3 else 4);
            const B := U(if U3 is Sum then 3 else 4); const c := (A::from(1), B::from(1));"
        )),
        "U3 × U4"
    );
}

#[track_caller]
fn assert_class_problem(declaration: &str, problem: (&str, &str)) {
    assert_problems(&format!("{CLASSES} {declaration}"), &[problem]);
}

#[test]
fn types_need_the_instances_that_are_asked_for() {
    for (declaration, problem) in [
        ("const a := U3::empty;", ("`U3` has no `empty`", "empty")),
        (
            "const a := total(());",
            ("`Unit` has no instance of `Sum`", "total"),
        ),
        (
            "const a := total((U8::from(1), ()));",
            ("`U8 × Unit` has no instance of `Sum`", "total"),
        ),
        (
            "const a := Zero(U3)::empty;",
            ("`U3` has no instance of `Zero`", "Zero(U3)::empty"),
        ),
        (
            "const a := Zero(U8)::add;",
            ("`Zero(U8)` has no `add`", "add"),
        ),
        (
            "const a: ∀T. T -> T := x => T::empty;",
            ("`T` has no `empty`", "empty"),
        ),
        (
            "const a: ∀T where T is Zero. T -> T := x => total(x)(x);",
            ("`T` has no instance of `Sum`", "total"),
        ),
        (
            "const a: ∀T. T -> T ~> T := total;",
            ("`T` has no instance of `Sum`", "total"),
        ),
        (
            "const a: Bool := U8 is U8;",
            ("this isn't a class that is only missing its type", "U8"),
        ),
        (
            "const a: Bool := U8 is Into;",
            ("this isn't a class that is only missing its type", "Into"),
        ),
        (
            "const a: Bool := Option is Zero;",
            ("expected `$`, found `$ -> $`", "Option"),
        ),
    ] {
        assert_class_problem(declaration, problem);
    }
}

#[test]
fn classes_and_instances_must_fit_together() {
    for (declaration, problem) in [
        (
            "instance Sum(Unit) := (add := _ => _ => ());",
            ("`Unit` has no instance of `Zero`", "Sum(Unit)"),
        ),
        (
            "instance Zero(Unit) := ();",
            ("this instance needs a `empty`", "Zero(Unit)"),
        ),
        (
            "instance Zero(Unit) := (empty := (), one := ());",
            ("the class has no `one`", "one"),
        ),
        (
            "instance Zero(Unit) := (empty := 1);",
            ("expected `Unit`, found `a number`", "1"),
        ),
        (
            "instance ∀A. Zero(Unit) := (empty := ());",
            (
                "nothing after the dot uses this, so no use could decide it",
                "A",
            ),
        ),
        (
            "instance Zero(U8) := (empty := 1);",
            (
                "another instance could be for the same type, and there can only be one",
                "Zero(U8)",
            ),
        ),
        (
            "instance ∀A where A is Zero. Zero(A × U8) := (empty := (A::empty, 0));",
            (
                "another instance could be for the same type, and there can only be one",
                "∀A where A is Zero. Zero(A × U8)",
            ),
        ),
        (
            "instance Option(U8) := ();",
            ("this isn't a class that is only missing its type", "Option"),
        ),
        (
            "class Bad := Unit;",
            (
                "a class takes a type, so it needs a kind such as `$ -> $`",
                "Bad",
            ),
        ),
        (
            "class Bad: $ -> $ := T => T × T;",
            (
                "a class must give a product whose parts all have names",
                "T => T × T",
            ),
        ),
        (
            "class Nil: $ -> $ := T => (empty: T); instance Nil(U8) := (empty := 0); const a := U8::empty;",
            (
                "`Zero` and `Nil` both have this, so the class must be named",
                "empty",
            ),
        ),
        (
            "const a: U24 -> U8 := U8::into(x) => 1;",
            ("only `new` or a case can take a value apart", "U8::into"),
        ),
    ] {
        assert_class_problem(declaration, problem);
    }
}

#[test]
fn instances_that_need_themselves_end() {
    let source = "class Loop: $ -> $ := Loop;";
    let found = problems(source);
    assert!(found[0].0.contains("too many steps"), "{found:?}");
    let source = "type Box: $ -> $ := T => T; class Show: $ -> $ := T => (show: T -> Unit);
        instance ∀T where Box(T) is Show. Show(T) := (show := _ => ()); const a := U8::show;";
    let found = problems(source);
    assert!(
        found
            .iter()
            .any(|(message, _)| message.contains("too many steps")),
        "{found:?}"
    );
    assert_problems(
        "class A: (T: $) where T is B -> $ := T => (a: T);
        class B: (T: $) where T is A -> $ := T => (b: T);",
        &[(
            "a class can't require itself, even through another class",
            "A",
        )],
    );
}

const METERS: &str = "type Meters := U24; const m := Meters::new(3);
    type Pair := (a: U24) × (b: U24); const p := Pair::new(a := 1, b := 2);
    instance Add(Meters) := (
        (+) := Meters::new(a) => Meters::new(b) => Meters::new(a + b), zero := Meters::new(0),
    );
    instance Eq(Meters); instance Ord(Meters);";

#[test]
fn classes_supply_operators() {
    for declaration in [
        "const a: Meters := m + m + Meters::zero;",
        "const a: Bool := m == m && m != m && m < m && m <= m && m > m && m >= m;",
        "const a: Meters -> Meters ~> Meters := (+); const b: &Meters -> &Meters -> Bool := (>);",
        "const double: ∀T where T is Num. T -> T := x => x * (T::one + T::one) - T::zero;
        const a := (double(U8::from(3)), double(I24::from(3)));",
        "const max: ∀T where T is Ord. T -> T ~> T := a => b => if a >= b && a != b then a else b;
        const a: Meters := max(m)(m);",
        "const same: ∀T where T is Eq. T -> Bool := x => x == x; const a := same(());",
        "const f: ∀(n: Nat). U(n) -> U(n) := x => x + U(n)::one;",
        "const a: I1 := I1::one; const b: Int := Nat::one + Nat::zero;",
        // The other operators can come from any class.
        "class Bits: $ -> $ := T => ((&): T -> T ~> T) × ((<<): T -> T -> T);
        instance Bits(Pair) := ((&) := a => _ => a, (<<) := _ => b => b); const a: Pair := p & p << p;",
        // It doesn't matter how an operator is written.
        "class Same: $ -> $ := T => ((≤): &T -> &T -> Bool);
        instance Same(Pair) := ((<=) := _ => _ => true); const a := p >= p;",
        "instance Mul(Meters); instance Sub(Meters); instance Num(Meters); const a := m * m - m;",
        "type Box: $ -> $ := T => (value: T); instance ∀T where T is Eq. Eq(Box(T)) := (
            (==) := a => b => a.value == b.value,
            reflexive := x => T::reflexive(x.value),
            symmetric := x => y => T::symmetric(x.value)(y.value),
            transitive := x => y => z => T::transitive(x.value)(y.value)(z.value),
        ); const a := Box::new(value := m) == Box::new(value := m);",
        "type Wrap: $ -> $ := T => T; instance ∀T where T is Eq. Eq(Wrap(T));
        const a := Wrap::new(m) == Wrap::new(m);",
        "type Far := Meters; instance Eq(Far); const a := Far::new(m) == Far::new(m);",
    ] {
        let source = format!("{METERS} {declaration}");
        assert_eq!(problems(&source), [], "{declaration}");
    }
}

#[test]
fn operators_need_an_instance() {
    for (declaration, problem) in [
        (
            "const a := m - m;",
            ("`Meters` has no instance of `Sub`", "m - m"),
        ),
        (
            "const a := p < p;",
            ("`Pair` has no instance of `Ord`", "p < p"),
        ),
        (
            "const a := U8 == U8;",
            ("this operator can't be used on `$`", "U8 == U8"),
        ),
        (
            "const a := m ^ m;",
            ("this operator can't be used on `Meters`", "m ^ m"),
        ),
        (
            "const a := -m;",
            ("this operator can't be used on `Meters`", "-m"),
        ),
        (
            "const f: ∀T where T is Eq. T -> Bool := x => x < x;",
            ("`T` has no instance of `Ord`", "x < x"),
        ),
        (
            "class Plus: $ -> $ := T => ((+): T -> T ~> T); instance Plus(Meters);",
            ("`U24` has no instance of `Plus`", "Plus(Meters)"),
        ),
        (
            "class Plus: $ -> $ := T => ((+): T -> T ~> T); instance Plus(Meters) := ((+) := a => _ => a);
            const a := m + m;",
            (
                "`Add` and `Plus` both have this, so the class must be named",
                "m + m",
            ),
        ),
        (
            "class Two: $ -> $ -> $ := A => T => ((-): T -> T ~> T) × (x: A);
            instance Two(U8)(Meters) := ((-) := a => _ => a, x := 1); const a := m - m;",
            (
                "nothing decides the type of this, so it must be stated",
                "m - m",
            ),
        ),
        (
            "instance Sub(Meters); instance Num(Meters);",
            ("`Meters` has no instance of `Mul`", "Num(Meters)"),
        ),
        (
            "instance Add(U8 × U8);",
            (
                "`U8 × U8` isn't a `type`, so it has no contents to take this from",
                "Add(U8 × U8)",
            ),
        ),
        (
            "instance Eq(U8) := ((==) := _ => _ => true);",
            (
                "another instance could be for the same type, and there can only be one",
                "Eq(U8)",
            ),
        ),
        (
            "type Go := U8 -> U8; instance Eq(Go);",
            ("`U8 -> U8` has no instance of `Eq`", "Eq(Go)"),
        ),
        (
            "class Bad: $ -> $ := T => ((+): T -> T);",
            ("expected `T -> T ~> T`, found `T -> T`", "(+)"),
        ),
        (
            "class Bad: $ -> $ := T => (x: T) × ((==): &T -> &T -> T);",
            ("expected `&T -> &T -> Bool`, found `&T -> &T -> T`", "(==)"),
        ),
        (
            "class Bad: $ -> $ := T => ((!=): T -> T -> Bool);",
            (
                "no class can have `(!=)`: it is always the opposite of `==`",
                "(!=)",
            ),
        ),
        (
            "class Bad: $ -> $ := T => ((>): T -> T -> Bool);",
            (
                "no class can have `(>)`: it always follows from `<=`",
                "(>)",
            ),
        ),
        (
            "class Bad: $ -> $ := T => ((&&): T -> T -> T);",
            ("no class can have `(&&)`: it only works on `Bool`", "(&&)"),
        ),
    ] {
        assert_problems(&format!("{METERS} {declaration}"), &[problem]);
    }
}

#[test]
fn products_and_sums_are_compared_by_their_parts() {
    for source in [
        "const a := (1, 2) == (1, 2); const b := (1, (2, ())) < (3, (4, ()));",
        "const f: ((x: U8) × (y: I8)) -> Bool := p => p == p && p != p && p < p && p >= p;",
        "const f: ((a: U8) ⨿ (b: U8 × Int)) -> Bool := s => s == s && s <= s;",
        "const f: Option(Option(U8)) -> Bool := o => o == o && o < Option::none();",
        "const f: ∀T where T is Ord. T × Option(T) -> Bool := p => p == p && p < p;",
        "const same: ∀T where T is Eq. T -> T -> Bool := a => b => a == b; const a := same((1, 2))((3, 4));",
        // A later part is compared only if the earlier ones are equal.
        "const f: ((n: Nat) × U(n)) -> Bool := p => p == p && p < p;",
        "const f: ((n: Nat) × ((m: U(n)) where m > 0)) -> Bool := p => p == p;",
        "type List := (nil: Unit) ⨿ (cons: U8 × Box(List)); instance Eq(List); instance Ord(List);
        const f: List -> Bool := l => l == l && l < l;",
        "type Tree: $ -> $ := T => (leaf: Unit) ⨿ (node: Box(Tree(T)) × T × Box(Tree(T)));
        instance ∀T where T is Eq. Eq(Tree(T)); const f: Tree(U8 × U8) -> Bool := t => t == t;",
        "const a: U(if (U8 × (U8 -> U8)) is Eq then 3 else 9) := 511;",
    ] {
        assert_problems(source, &[]);
    }
    for (source, problem) in [
        (
            "const f: ((U8 -> U8) × U8) -> Bool := p => p == p;",
            ("`(U8 -> U8) × U8` has no instance of `Eq`", "p == p"),
        ),
        (
            "const f: ((a: U8) ⨿ (b: U8 -> U8)) -> Bool := s => s < s;",
            (
                "`(a: U8) ⨿ (b: U8 -> U8)` has no instance of `Ord`",
                "s < s",
            ),
        ),
        (
            "type Meters := U8; const f: (Meters × U8) -> Bool := p => p == p;",
            ("`Meters × U8` has no instance of `Eq`", "p == p"),
        ),
        (
            "const f: ∀T where T is Eq. T × T -> Bool := p => p < p;",
            ("`T × T` has no instance of `Ord`", "p < p"),
        ),
        (
            "const f: ((T: $) × T) -> Bool := p => p == p;",
            ("`(T: $) × T` has no instance of `Eq`", "p == p"),
        ),
        (
            "const f: ∀T. Option(T) -> Bool := o => o == o;",
            ("`Option(T)` has no instance of `Eq`", "o == o"),
        ),
        (
            "instance Eq(U8 × U8) := ((==) := _ => _ => true);",
            (
                "another instance could be for the same type, and there can only be one",
                "Eq(U8 × U8)",
            ),
        ),
    ] {
        assert_problems(source, &[problem]);
    }
}

/// Checks that the compiler knows a condition, by using it in a type.
fn assert_computed(declarations: &str, condition: &str) {
    let source = format!("{declarations} const r: U(if {condition} then 3 else 9) := 8;");
    assert_problems(&source, &[("this number doesn't fit in `U3`", "8")]);
}

#[test]
fn comparisons_of_products_and_sums_are_computed() {
    for condition in [
        "(1, 2) == (1, 2) && (1, 2) != (1, 3) && (1, 2) != (2, 2)",
        "(1, 2) < (1, 3) && (1, 3) < (2, 0) && !((1, 2) < (1, 2))",
        "(1, 2) <= (1, 2) && (1, 2) >= (1, 2) && (2, 0) > (1, 9)",
        "((1, 2), 3) < ((1, 3), 0) && () == ()",
    ] {
        assert_computed("", condition);
    }
    let options =
        "const none: Option(U8) := Option::none(); const one: Option(U8) := Option::some(1);
        const two: Option(U8) := Option::some(2);";
    assert_computed(options, "one == one && one != two && one != none");
    assert_computed(
        options,
        "none < one && one < two && !(one < none) && none <= none",
    );
    let list =
        "type List := (nil: Unit) ⨿ (cons: U8 × Box(List)); instance Eq(List); instance Ord(List);
        const a := List::cons((1, Box::new(List::nil()))); const b := List::cons((1, Box::new(a)));";
    assert_computed(list, "a == a && a != b && a < b");
    // The second parts have different types, so only the first ones can decide.
    let sized = "type Sized := (n: Nat) × (v: U(n)); instance Eq(Sized); instance Ord(Sized);
        const a := Sized::new((n := 3, v := 7)); const b := Sized::new((n := 4, v := 7));";
    assert_computed(sized, "a == a && a != b && a < b");
}

#[test]
fn instances_are_computed() {
    for (declarations, condition) in [
        (
            "type Same := U8; instance Eq(Same) := ((==) := _ => _ => true); const a := Same::new(1);
            const b := Same::new(2);",
            "a == b && !(a != b) && (a, 3) == (b, 3) && (a, 3) != (b, 4)",
        ),
        (
            "type Down := U8; instance Eq(Down);
            instance Ord(Down) := ((<=) := Down::new(a) => Down::new(b) => b <= a);",
            "Down::new(2) < Down::new(1) && Down::new(1) >= Down::new(2)",
        ),
        (
            "type Pair := U8 × U8; instance Eq(Pair); instance Add(Pair) := (
                (+) := Pair::new((a, b)) => Pair::new((c, d)) => Pair::new((a + c, b + d)),
                zero := Pair::new((0, 0)),
            );",
            "Pair::new((1, 200)) + Pair::new((3, 100)) == Pair::new((4, 44))",
        ),
        // One instance for many types uses those of the parts.
        (
            "class Size: $ -> $ := T => (size: Int); instance ∀(n: Nat). Size(U(n)) := (size := n);
            instance ∀A where A is Size. ∀B where B is Size. Size(A × B) := (size := A::size + B::size);",
            "(U8 × (U3 × U1))::size == 12",
        ),
    ] {
        assert_computed(declarations, condition);
    }
    assert_problems(
        "type M := U8; instance Add(M) := ((+) := a => b => a + b, zero := M::new(0));
        const r: U(if M::new(1) + M::new(1) == M::zero then 3 else 9) := 8; instance Eq(M);",
        &[(
            "computing this at compile time takes too many steps",
            "U(if M::new(1) + M::new(1) == M::zero then 3 else 9)",
        )],
    );
}

#[test]
fn generic_functions_are_computed() {
    for (declarations, condition) in [
        (
            "const same: ∀T where T is Eq. T -> T -> Bool := a => b => a == b;",
            "same((1, 2))((1, 2)) && !same(Option::some(3))(Option::none())",
        ),
        // `T` decides where the sum wraps around.
        (
            "const x: U8 := 200; const y: U9 := 200;
            const twice: ∀T where T is Add && T is Copy. T -> T := a => a + a + T::zero;",
            "twice(x) == 144 && twice(y) == 400",
        ),
        (
            "const x: U8 := 200; const twice: ∀(n: Nat). U(n) -> U(n) := a => (+)(a)(a);
            const four: ∀(n: Nat). U(n) -> U(n) := a => twice(twice(a));",
            "twice(x) == 144 && four(x) == 32",
        ),
        (
            "const x: U8 := 200; const twice: (n: Nat) -> U(n) -> U(n) := n => a => a + a;",
            "twice(8)(x) == 144",
        ),
        (
            "const wrap: ∀(n: Nat). Int -> U(n) := a => U(n)::wrapping_from(a); const f: Int -> U8 := wrap;",
            "f(300) == 44",
        ),
        (
            "const both: (∀T. T -> T) -> Bool := f => f(1) == 1 && f((1, 2)) == (1, 2);",
            "both(x => x)",
        ),
    ] {
        assert_computed(declarations, condition);
    }
}

#[test]
fn the_standard_file_has_no_problems() {
    // Only there does the compiler supply instances. In a copy, these are other classes.
    let missing = |ty: &str, class: &str, text: &str| {
        let message = format!("`{ty}` has no instance of `{class}`");
        (message, text.to_owned())
    };
    let option = "(none: Unit) ⨿ (some: T)";
    let generic = |class: &str, ty: &str| {
        let text = format!("∀T where T is {class}. {class}({ty}(T))");
        missing(option, class, &text)
    };
    let pointer = |class: &str| {
        let text = format!("∀T. {class}(Pointer(T))");
        missing("(address: U64)", class, &text)
    };
    let supplied = |ty: &str, class: &str| {
        let message = format!("`{ty}` isn't a `type`, so it has no contents to take this from");
        (message, format!("{class}({ty})"))
    };
    let mut expected = vec![
        missing("M", "Monad", ">>="),
        supplied("IO", "Monad"),
        missing("M", "Monad", ">>="),
        generic("Eq", "Option"),
        generic("Ord", "Option"),
        supplied("Int", "Clone"),
        generic("Clone", "Option"),
        generic("Copy", "Option"),
    ];
    expected.extend(["Copy", "Clone", "Eq"].map(pointer));
    let passed = ["U8", "U16", "U32", "U64", "I8", "I16", "I32", "I64", "Unit"];
    expected.extend(passed.map(|ty| supplied(ty, "Foreign")));
    expected.push(pointer("Foreign"));
    let expected: Vec<_> = expected
        .iter()
        .map(|(message, text)| (&**message, &**text))
        .collect();
    assert_problems(resolver::prelude().source(), &expected);
}

#[test]
fn loops_are_functions() {
    for source in [
        "const sum_to: U24 -> U24 := n => loop((n, 0))(match {
             (0, total) => Step::done(total), (i, total) => Step::again((i - 1, total + i)) });",
        "const f: Int -> IO(Int) := n => IO::loop(n)(i =>
             IO::pure(if i <= 0 then Step::done(0) else Step::again(i - 1)));",
        "const f: U8 -> Option(U8) := n => Option::loop(n)(i =>
             if i == 9 then Option::none() else Option::some(Step::done(i)));",
        "const f: IO(Int) -> IO(Unit) ~> IO(Unit) := a => b => @{ let _ <- a; b };
         const g: IO(Unit) := forever(() => @{ let n <- IO::pure(3); IO::pure(()); });",
        // Every instance of `Monad` gets its own.
        "type Maybe: $ -> $ := T => Option(T);
         instance Monad(Maybe) := (
             pure := x => Maybe::new(Option::some(x)),
             (>>=) := m => f => match {
                 Maybe::new(Option::some(x)) => f(x),
                 Maybe::new(Option::none()) => Maybe::new(Option::none()) }(m));
         const a: Maybe(U8) := Maybe::loop(3)(x => Maybe::new(Option::some(Step::done(x))));
         const b: Maybe(U8) := forever(() => a);",
        // The library's own code, where the moves are checked as in any other file.
        "const again: ∀M where M is Monad. ∀S. ∀R. S -> (S -> M(Step(S)(R))) ~> M(R) :=
             start => step => step(start) >>= match {
                 Step::again(next) => M::loop(next)(step), Step::done(result) => M::pure(result) };
         const always: ∀M where M is Monad. ∀A. ∀B. (Unit -> M(A)) -> M(B) :=
             make => M::loop(())(_ => make(()) >>= (_ => M::pure(Step::again(()))));",
        // It isn't a keyword.
        "const loop: U8 -> U8 := x => x; const a: U8 := loop(3);",
    ] {
        assert_problems(source, &[]);
    }
    assert_problems(
        "const f: U8 -> Unit := n => { claim loop(n)(x => Step::done(x)) == n; };",
        &[(
            "`loop` might never end, so only code that runs can use it",
            "loop",
        )],
    );
}

/// Some actions, and a type whose actions can't be joined.
const ACTIONS: &str = "type Box: $ -> $ := T => (value: T);
    const save: U24 -> IO(Unit) := _ => IO::pure(()); const load: IO(U24) := IO::pure(5);
    const find: U24 -> Option(U24) := n => Option::some(n); const box := Box::new(value := ());";

#[test]
fn actions_are_joined() {
    for (action, ty) in [
        ("@{ save(1); load }", "IO(U24)"),
        ("@{ save(1); }", "IO(Unit)"),
        ("@{ let n <- load; ret n == 1; }", "IO(Bool)"),
        (
            "@{ let n: U24 <- load; let m := n + 1; save(m) }",
            "IO(Unit)",
        ),
        (
            "@{ let a <- find(1); let b <- find(a); ret (a, b); }",
            "Option(U24 × U24)",
        ),
        (
            "@{ let n <- load; if n > 1 then save(n); if n > 2 then save(n) }",
            "IO(Unit)",
        ),
        (
            "@{ let n <- load; if n > 1 then save(n) else if n > 2 then save(2) }",
            "IO(Unit)",
        ),
        (
            "@{ let n <- @{ load }; let _ <- load; let () <- save(n); ret; }",
            "IO(Unit)",
        ),
        ("load >>= n => save(n) >>= _ => load", "IO(U24)"),
        ("(>>=)(find(1))(find)", "Option(U24)"),
        ("load >>= n => IO::pure(n == 1)", "IO(Bool)"),
        (
            "@{ type Id := U24; let id <- find(2); ret Id::new(id); find(3) }",
            "Option(Id)",
        ),
    ] {
        // The statement after `ret` in the last one never runs.
        let source = format!("{ACTIONS} const a := {action};");
        assert_eq!(last_type(&source), ty, "{action}");
    }
    for declaration in [
        "const a: IO(Unit) := @{};",
        "const a: Option(U8) := @{ ret 1; };",
        "const a: ∀M where M is Monad. M(Unit) -> M(U8) := step => @{ step; ret 5; };",
        "const a: ∀M where M is Monad. ∀A. ∀B. M(A) -> (A ~> M(B)) ~> M(B) := (>>=);",
        "const a: Bool -> IO(Unit) := b => @{ save(1); } if b else @{ ret; };",
        // The block uses the standard class, whatever this file declares.
        "class Monad: ($ -> $) -> $ := M => ((>>=): M(Unit)); const a: Option(U24) := @{ find(1) };",
        "type State: $ -> $ -> $ := S => T => S ~> T × S;
        instance ∀S. Monad(State(S)) := (
            pure := x => State::new(s => (x, s)),
            (>>=) := State::new(run) => next => State::new(s => {
                let (x, rest) := run(s);
                let State::new(then_run) := next(x);
                then_run(rest)
            }),
        );
        const tick: State(U8)(U8) := State::new(s => (s, s + 1));
        const a: State(U8)(U8) := @{ let x <- tick; let y <- tick; ret x + y; };",
    ] {
        assert_problems(&format!("{ACTIONS} {declaration}"), &[]);
    }
}

#[test]
fn actions_must_fit_together() {
    let undecided = "nothing decides the type of this, so it must be stated";
    for (action, problem) in [
        (
            "@{ 1; load }",
            ("expected an action, found `a number`", "1"),
        ),
        (
            "@{ save; load }",
            ("expected an action, found `U24 -> IO(Unit)`", "save"),
        ),
        (
            "@{ let n <- U8::from(1); load }",
            ("expected an action, found `U8`", "U8::from(1)"),
        ),
        (
            "@{ save(1); find(1) }",
            ("expected `IO(_)`, found `Option(U24)`", "find(1)"),
        ),
        (
            "@{ let n <- load; save(()) }",
            ("expected `U24`, found `Unit`", "()"),
        ),
        ("@{ box; box }", ("`Box` has no instance of `Monad`", "@")),
        ("@{ ret (); }", (undecided, "@")),
        ("@{ save(1); ret 1; }", (undecided, "1")),
        (
            "@{ load; save(1) }",
            ("nothing uses the result of this step", "load"),
        ),
        (
            "@{ if true then load; save(1) }",
            ("expected `IO(Unit)`, found `IO(U24)`", "load"),
        ),
        (
            "@{ let n <- if true then save(1); ret n; }",
            (
                "this `if` needs an `else`, since it has to have a value",
                "if true then save(1)",
            ),
        ),
        (
            "@{ let Option::some(n) <- IO::pure(find(1)); ret n; }",
            ("nothing covers `Option::none()`", "Option::some(n)"),
        ),
        ("load >>= n => n", ("expected `IO(_)`, found `U24`", "n")),
        (
            "load >>= save(1)",
            ("expected `U24 ~> IO(_)`, found `IO(Unit)`", "save(1)"),
        ),
        (
            "U8::from(1) >>= save",
            ("expected an action, found `U8`", "U8::from(1)"),
        ),
    ] {
        assert_problems(&format!("{ACTIONS} const a := {action};"), &[problem]);
    }
    for (ty, block, problem) in [
        (
            "U24",
            "@{ load }",
            ("expected `U24`, found `an action`", "@{ load }"),
        ),
        (
            "U24 × U24",
            "@{ load }",
            ("expected `U24 × U24`, found `an action`", "@{ load }"),
        ),
        (
            "IO(Unit)",
            "@{ load }",
            ("expected `IO(Unit)`, found `IO(U24)`", "load"),
        ),
        (
            "IO(U24)",
            "@{ save(1); }",
            ("expected `U24`, found `Unit`", "@{ save(1); }"),
        ),
        (
            "IO(U24)",
            "@{ ret; }",
            ("expected `U24`, found `Unit`", "ret"),
        ),
        (
            "IO(U24)",
            "@{ ret (); }",
            ("expected `U24`, found `Unit`", "()"),
        ),
    ] {
        assert_problems(&format!("{ACTIONS} const a: {ty} := {block};"), &[problem]);
    }
    assert_problems(
        "instance Monad(IO) := (pure := IO::pure, (>>=) := (>>=));",
        &[(
            "another instance could be for the same type, and there can only be one",
            "Monad(IO)",
        )],
    );
}

/// Describes each name that has a type, with the text that it refers to.
fn names(source: &str) -> Vec<String> {
    let file = parse_file(source);
    let checked = check(&file, &resolve(&file));
    assert_eq!(checked.diagnostics(), [], "{source}");
    let text = |id| {
        let node = file.ast().get(id).unwrap();
        let span = match &node.kind {
            ast::ExprKind::Member { member, .. } | ast::ExprKind::Associated { member, .. } => {
                member.unwrap().span
            }
            _ => node.span,
        };
        (span.byte_start, &source[span.byte_start..span.byte_end])
    };
    let mut found: Vec<_> = file
        .ast()
        .iter()
        .filter_map(|(id, _)| Some((id, checked.name(id)?)))
        .map(|(id, name)| {
            let (start, text_here) = text(id);
            let mut line = format!("{text_here}: {}", name.ty.as_deref().unwrap_or("?"));
            if let Some(member) = name.member {
                line = format!("{line}, {member:?}");
            }
            if let Some(definition) = name.definition {
                let (start, text) = text(definition);
                line = format!("{line}, {text} at {start}");
            }
            (start, line)
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, line)| line).collect()
}

#[test]
fn names_have_types_and_refer_to_parts() {
    assert_eq!(
        names(
            "type Point := (x: U24) × (y: U8);
const f: Point -> U24 := Point::new(x := a, y := _) => { let b := a + 1; b };
const start := Point::new(x := 1, y := 2); const a := start.0;"
        ),
        [
            "Point: $",
            "x: U24",
            "y: U8",
            "f: Point -> U24",
            "new: (x: U24) × (y: U8) -> Point, New, Point at 5",
            "x: U24, x at 15",
            "a: U24",
            "y: U8, y at 27",
            "b: U24",
            "start: Point",
            "new: (x: U24) × (y: U8) -> Point, New, Point at 5",
            "x: U24, x at 15",
            "y: U8, y at 27",
            "a: U24",
            "0: U24, Part, x at 15",
        ]
    );
    assert_eq!(
        names(
            "type Maybe: $ -> $ := T => (none: Unit) ⨿ (some: T);
const a: Maybe(U8) := Maybe::some(5);
class Default: $ -> $ := T => (default: T); instance Default(U8) := (default := 1);
const b: U8 := U8::default; const c := U8::wrapping_from(300); const d: Option(U8) := Option::none();"
        ),
        [
            "Maybe: $ -> $",
            "T: $",
            "none: Unit",
            "some: T",
            "a: Maybe(U8)",
            "some: U8 -> Maybe(U8), Case, some at 45",
            "Default: $ -> $",
            "T: $",
            "default: T",
            "default: U8, default at 124",
            "b: U8",
            "default: U8, Operation, default at 124",
            "c: U8",
            "wrapping_from: Int -> U8, Operation",
            "d: Option(U8)",
            "none: Unit -> Option(U8), Case",
        ]
    );
}

#[test]
fn values_can_have_fewer_parts_than_their_type() {
    assert_problems(
        "const a: U8 × U8 := (); const b := a.1;",
        &[("expected `U8 × U8`, found `Unit`", "()")],
    );
}

#[test]
fn documentation_examples_use_the_file_and_can_hide_its_names() {
    let source = "/// ```
/// add(1)(2)
/// ```
/// ```ogre
/// const add := false;
/// const answer: Bool := add;
/// ```
/// ```
/// { let x: U8 := 2; add(x)(x) }
/// ```
const add: U8 -> U8 -> U8 := x => y => x + y;";
    let file = parser::parse_file(source);
    let resolution = resolver::resolve(&file);
    assert_eq!(
        crate::example_problems(&file, &resolution, LintLevels::default()),
        []
    );
}

#[test]
fn documentation_examples_report_errors_at_the_original_positions() {
    let source = "/** Docs.
 * ```ogre
 * const bad: U8 := true;
 * ```
 */
const a := 1;
/// ```
/// missing
/// ```
const b := 2;";
    let file = parser::parse_file(source);
    let problems = crate::example_problems(&file, &resolver::resolve(&file), LintLevels::default());
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!(problems[0].span.start.line, 2);
    assert_eq!(problems[1].span.start.line, 7);
    assert_eq!(
        &source[problems[1].span.byte_start..problems[1].span.byte_end],
        "missing"
    );
    assert!(
        problems
            .iter()
            .all(|problem| problem.severity == syntax::Severity::Error)
    );
}

#[test]
fn error_examples_need_an_error_and_other_languages_are_ignored() {
    let source = "/// ```error
/// missing
/// ```
/// ```ogre,error
/// const bad: U8 := false;
/// ```
/// ```text
/// not Ogre!
/// ```
/// ```error
/// 1
/// ```
const a := 1;";
    let file = parser::parse_file(source);
    let problems = crate::example_problems(&file, &resolver::resolve(&file), LintLevels::default());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(
        problems[0].message,
        "documentation example marked `error` has no error"
    );
    assert_eq!(problems[0].span.start.line, 9);
}

#[test]
fn examples_keep_utf8_and_line_endings_and_stop_at_the_code() {
    for newline in ["\n", "\r\n", "\r"] {
        let source = [
            "/** é",
            " * ```",
            " * missing",
            " * ```",
            " */",
            "const a := 1;",
        ]
        .join(newline);
        let file = parser::parse_file(&source);
        let problems =
            crate::example_problems(&file, &resolver::resolve(&file), LintLevels::default());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].span.start.line, 2);
        assert_eq!(problems[0].span.start.column, 3);
        assert_eq!(
            &source[problems[0].span.byte_start..problems[0].span.byte_end],
            "missing"
        );
    }
    let source = "/// ```\n/// (1 +\n/// ```\nconst a := 1;";
    let file = parser::parse_file(source);
    let problems = crate::example_problems(&file, &resolver::resolve(&file), LintLevels::default());
    assert_ne!(problems, []);
    assert!(
        problems
            .iter()
            .all(|problem| problem.span.byte_end <= source.find("\n/// ```\nconst").unwrap())
    );
}

#[test]
fn examples_do_not_share_declarations_and_warnings_are_not_errors() {
    let source = "/// ```\n/// const own: U8 := 1;\n/// ```\n/// ```\n/// own\n/// ```\n/// ```error\n/// { let unused: U8 := 1; () }\n/// ```\nconst a: U8 := 1;";
    let file = parser::parse_file(source);
    let problems = crate::example_problems(&file, &resolver::resolve(&file), LintLevels::default());
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!(problems[0].span.start.line, 4);
    assert_eq!(
        problems[1].message,
        "documentation example marked `error` has no error"
    );
    let source = "/**\n\u{a0}* ```\n\u{a0}* missing\n\u{a0}* ```\n*/";
    let file = parser::parse_file(source);
    let problems = crate::example_problems(&file, &resolver::resolve(&file), LintLevels::default());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].span.start.column, 3);
}

#[test]
fn values_that_a_plain_block_discards_are_a_lint() {
    let message = "nothing uses this value";
    let more = "const g: U8 -> U8 := x => x; const h: (x: U8) -> Unit where x == x := _ => ();
        const k: U8 -> (n: U8) where n != 0 := _ => 1;";
    for (function, discarded) in [
        ("(x: U8) => { g(x); x }", vec!["g(x)"]),
        ("(x: U8) => { g(x); }", vec!["g(x)"]),
        ("(x: U8) => { { g(x); 1 }; x }", vec!["{ g(x); 1 }", "g(x)"]),
        (
            "(x: U8) => @{ let y := { g(x); x }; let _ <- Option::some(y); }",
            vec!["g(x)"],
        ),
        // `let _` says that the value isn't needed.
        ("(x: U8) => { let _ := g(x); x }", vec![]),
        ("(x: U8) => { ; x }", vec![]),
        // These say something about the values around them.
        ("(x: U8) => { h(x); (k(x)); x }", vec![]),
        ("(x: U8) => { h; x }", vec!["h"]),
    ] {
        let source = format!("{more} const f := {function};");
        let expected: Vec<_> = discarded.iter().map(|text| (message, *text)).collect();
        assert_problems(&source, &expected);
    }
    let file = parse_file("const a: U8 := { (); 2 };");
    let resolution = resolve(&file);
    let error = LintLevels::default().with(syntax::Lint::DiscardedValue, syntax::LintLevel::Error);
    assert!(check_with_lints(&file, &resolution, error).has_errors());
    let off = LintLevels::default().with(syntax::Lint::DiscardedValue, syntax::LintLevel::Off);
    assert_eq!(check_with_lints(&file, &resolution, off).diagnostics(), []);
}

#[test]
fn parts_of_classes_can_depend_on_earlier_ones() {
    let class = "class Sized: $ -> $ := T => (size: Nat) × (get: T -> U(size));
        instance Sized(U8) := (size := 3, get := _ => 7);";
    for source in [
        "const a: U3 := U8::get(1);",
        "const a: ∀T where T is Sized. T -> U(T::size) := T::get;",
    ] {
        assert_problems(&format!("{class} {source}"), &[]);
    }
    assert_problems(
        &format!("{class} instance Sized(Bool) := (size := 2, get := _ => 7);"),
        &[("this number doesn't fit in `U2`", "7")],
    );
}

#[test]
fn functions_that_can_be_called_once() {
    for source in [
        "const a: (U8 ~> U8) -> U8 := f => f(1); const b: U8 -> U8 := x => x; const c: U8 := a(b) + a(x => x);",
        "const a: (U8 ~> U8) -> U8 := f => f(1); const b: (U8 -> U8) -> U8 := a;",
        "const a: U8 -> U8 -> U8 := x => _ => x; const b: U8 ~> U8 ~> U8 := a; const c: U8 ~> U8 -> U8 := a;",
        "const a: (n: Nat) -> U(n) := _ => 0; const b: (n: Nat) ~> U(n) := a;",
        "const a: ∀A. ∀B. A -> (A ~> B) ~> B := x => f => f(x); const b: Bool := a(())(y => y == ());",
        // The arrow of a function without a stated type can be decided later.
        "const a: Option(U8 ~> U8) := Option::some(x => x); const b: Option(U8 -> U8) := Option::some(x => x);",
        "const a: U8 := { let f := x => x; let g: U8 ~> U8 := f; g(1) }; const b: U8 := { let f := x => x; let g: U8 -> U8 := f; g(1) + g(2) };",
        "const a: (U8 ~> U8) -> U8 := f => { let g := h => h(1); g(f) };",
    ] {
        assert_problems(source, &[]);
    }
    for (source, found, message) in [
        (
            "const a: (U8 ~> U8) -> U8 -> U8 := f => f;",
            "f",
            "expected `U8 -> U8`, found `U8 ~> U8`",
        ),
        (
            "const a: U8 ~> U8 -> U8 := x => _ => x; const b: U8 -> U8 -> U8 := a;",
            "a",
            "expected `U8 -> U8 -> U8`, found `U8 ~> U8 -> U8`",
        ),
        (
            "const a: (U8 -> U8) -> U8 := f => f(1); const b: (U8 ~> U8) -> U8 := a;",
            "a",
            "expected `(U8 ~> U8) -> U8`, found `(U8 -> U8) -> U8`",
        ),
        (
            "const a: (n: Nat) ~> U(n) := _ => 0; const b: (n: Nat) -> U(n) := a;",
            "a",
            "expected `(n: Nat) -> U(n)`, found `(n: Nat) ~> U(n)`",
        ),
        // Nothing is converted inside another type.
        (
            "const a: Option(U8 -> U8) -> Option(U8 ~> U8) := b => b;",
            "b",
            "expected `Option(U8 ~> U8)`, found `Option(U8 -> U8)`",
        ),
    ] {
        assert_problems(source, &[(message, found)]);
    }
    assert_problems(
        "class X: $ ~> $ := T => (x: T);",
        &[(
            "a class takes a type, so it needs a kind such as `$ -> $`",
            "X",
        )],
    );
}

#[test]
fn borrowed_values_have_their_own_type() {
    let point = "type Point := (x: U8) × (y: U8);";
    let list = "type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
        const length: ∀T. &List(T) -> Int := match {
            List::empty() => 0, List::more(_, Box::new(rest)) => 1 + length(rest) };";
    for (source, ty) in [
        (
            "const R: Lifetime -> $ := a => Ref(a)(U8);",
            "Lifetime -> $",
        ),
        (
            "const f: &(U8 -> U8) -> &Option(U8 × U8) -> &(&U8) -> U8 := missing;",
            "&(U8 -> U8) -> &Option(U8 × U8) -> & &U8 -> U8",
        ),
        (
            "const f: ∀(a: Lifetime). Ref(a)(U8) -> Ref(a)(Option(U8)) := missing;",
            "∀(a: Lifetime). Ref(a)(U8) -> Ref(a)(Option(U8))",
        ),
    ] {
        assert_eq!(
            last_type(&format!("const missing: ∀T. T := missing; {source}")),
            ty
        );
    }
    for source in [
        &format!("{list} const f: List(U8) -> Int := l => length(&l);"),
        &format!("{point} const f: &Point -> &U8 := p => p.x;"),
        &format!("{point} const f: &Point -> Bool := p => p.x == p.y && p.0 < 9;"),
        &format!("{point} const f: &Option(Point) -> Bool := match {{ Option::some(p) => p.x == 1, _ => false }};"),
        "const f: U8 -> &U8 -> Bool := a => b => a == b && b == a && &a == b && b != 3;",
        "const f: &(&U8) -> Bool := r => r == 1;",
        "const f: &(U8 × Option(U8)) -> Bool := p => { let (a, b) := p; a == 1 && b == Option::none() };",
        "const f: &(U8 × U8) -> Option(&U8) := (a, _) => Option::some(a);",
        "const f: U8 -> U8 := n => n & 3 & n;",
        // The type can be open at first.
        "const f: ∀A. ∀B. (&A -> B) -> A -> B := g => x => g(&x); const a: Bool := f((n: &U8) => n == 1)(1);",
        "const f: ∀M. ∀A. &M(A) -> &M(A) := x => x; const a := f(&Option::some(1)) == Option::some(3);",
        // The conditions of a type hold for borrowed values too.
        "const f: &((n: U8) where n > 0) -> Unit := n => { claim n > 0; };",
        "const f: &((n: U8) where n > 0) -> Unit := _ => (); const g: U8 -> Unit := n => if n > 0 then f(&n) else ();",
        "const f: ((n: &U8) where n > 0) -> Unit := n => { claim n > 0; };",
        // Proofs about them can use a smaller part.
        "type N := (z: Unit) ⨿ (s: Box(N)); instance Eq(N);
         const f: (n: &N) -> Unit where n == n := match { N::z() => (), N::s(Box::new(m)) => { f(m); } };",
        // They are as good as others when compiling.
        "const f: &(U8 × U8) -> Bool := p => p.0 == 1; const a: U(if f(&(1, 2)) then 3 else 9) := 7;",
        "type A: Lifetime -> $ := a => Option(Ref(a)(A(a)));",
    ] {
        assert_problems(source, &[]);
    }
}

#[test]
fn borrowed_values_are_not_the_values_themselves() {
    for (source, problems) in [
        (
            "const f: &U8 -> U8 := x => x;",
            &[("expected `U8`, found `&U8`", "x")][..],
        ),
        (
            "const g: &U8 -> Unit := _ => (); const f: U8 -> Unit := x => g(x);",
            &[("expected `&U8`, found `U8`", "x")],
        ),
        (
            "const f: &(U8 × U8) -> U8 := p => p.0;",
            &[("expected `U8`, found `&U8`", "p.0")],
        ),
        (
            "const f: &(U8 × U8) -> U8 := (a, _) => a;",
            &[("expected `U8`, found `&U8`", "a")],
        ),
        (
            "const f: &U1 -> U8 := match { 0 => 1 };",
            &[("nothing covers `1`", "match")],
        ),
        (
            "const f: &(Option(U1) × U1) -> U8 := match { (Option::none(), _) => 1, (Option::some(0), 1) => 2 };",
            &[("nothing covers `(Option::some(0), 0)`", "match")],
        ),
        (
            "const f: &((n: U8) where n > 0) -> Unit := _ => (); const g: U8 -> Unit := n => f(&n);",
            &[(
                "this might not meet the condition of `(n: U8) where n > 0`",
                "n",
            )],
        ),
        (
            "const r := &$;",
            &[("this operator can't be used on `$$`", "&$")],
        ),
        (
            "const r := &Option;",
            &[("this operator can't be used on `$ -> $`", "&Option")],
        ),
    ] {
        assert_problems(source, problems);
    }
}

/// Types for the tests about copies.
const COPIES: &str = "
    type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
    instance ∀T where T is Clone. Clone(List(T));
    type Point := (x: U8) × (y: U8); instance Clone(Point); instance Copy(Point);
    type Id := U8;";

#[test]
fn borrowed_values_can_be_copied() {
    for source in [
        "const f: &(U8 × U8) -> U8 := (a, b) => *a + *b;",
        "const f: &(U8 × U8) -> U8 := p => (*p.0) ** 2 * *p.1;",
        "const f: &Point -> Point := p => *p;",
        "const f: &Option(U8 × Point) -> Option(U8 × Point) := o => *o;",
        "const f: ∀(a: Lifetime). &Ref(a)(U8) -> Ref(a)(U8) := x => *x;",
        "const f: ∀(a: Lifetime). &Ref(a)(List(U8)) -> Ref(a)(List(U8)) := x => *x;",
        "const f: ∀T where T is Copy. T -> T × T := x => (x, *&x);",
        "const f: &List(U8) -> List(U8) := l => List::clone(l);",
        "const f: &Int -> Int := n => Int::clone(n) + 1;",
        "const f: ∀T where T is Clone. &T -> T := x => T::clone(x);",
        "const f: ∀T where T is Copy. &T -> T := x => T::clone(x);",
        "const f: (&U8 × &Int) -> Bool := p => p == p && p < p;",
        // Cloning gives the same value, unless someone wrote something else.
        "const f: (x: U8) -> Unit := x => { claim U8::clone(&x) == x && Int::clone(&3) == 3 && *&x == x; };",
        "instance Eq(Point); const f: (x: Point) -> Unit := x => { claim Point::clone(&x) == x; };",
        "instance Eq(Id); instance Clone(Id) := (clone := _ => Id::new(1));
         const a: Unit := { claim Id::clone(&Id::new(3)) == Id::new(1); };",
    ] {
        assert_problems(&format!("{COPIES} {source}"), &[]);
    }
}

#[test]
fn only_some_types_can_be_copied_freely() {
    let written = "only a `type` can have `Copy`, without a value, as in `instance Copy(Type);`";
    for (source, problems) in [
        (
            "const f: &(U8 × U8) -> U8 := (a, _) => a + 1;",
            &[("expected `U8`, found `&U8`", "a")][..],
        ),
        (
            "const f: &List(U8) -> List(U8) := l => *l;",
            &[("`List(U8)` has no instance of `Copy`", "l")],
        ),
        (
            "const f: &Int -> Int := n => *n;",
            &[("`Int` has no instance of `Copy`", "n")],
        ),
        (
            "const f: ∀T where T is Clone. &T -> T := x => *x;",
            &[("`T` has no instance of `Copy`", "x")],
        ),
        (
            "const f: U8 -> U8 := x => *x;",
            &[("expected `&_`, found `U8`", "x")],
        ),
        (
            "instance Copy(Id);",
            &[("`Id` has no instance of `Clone`", "Copy(Id)")],
        ),
        (
            "instance Copy(List(U8));",
            &[(
                "`(empty: Unit) ⨿ (more: U8 × Box(List(U8)))` has no instance of `Copy`",
                "Copy(List(U8))",
            )],
        ),
        (
            "instance Copy(List(U8)) := ();",
            &[(written, "Copy(List(U8))")],
        ),
        (
            "const f: (x: Id) -> Unit := x => { claim Id::clone(&x) == x; };",
            &[("`Id` has no `clone`", "clone")],
        ),
        (
            "const f: ∀T where T is Eq && T is Clone. (x: T) -> Unit := x => { claim T::clone(&x) == x; };",
            &[("this claim can't be proven", "T::clone(&x) == x")],
        ),
    ] {
        assert_problems(&format!("{COPIES} {source}"), problems);
    }
}
