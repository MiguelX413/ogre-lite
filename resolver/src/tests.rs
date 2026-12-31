use super::*;
use ast::ExprKind;
use parser::{ParseOptions, parse_file, parse_file_with_options};
use std::num::NonZeroUsize;
use syntax::{Lint, LintLevel};

/// Resolves a file without reporting unused names.
fn resolve_quietly(file: &ParsedFile<'_>) -> Resolution {
    let lints = LintLevels::default()
        .with(Lint::UnusedName, LintLevel::Off)
        .with(Lint::DiscardedValue, LintLevel::Off);
    resolve_with_lints(file, lints)
}

/// Lists each use of a name with the line and column of its definition.
fn uses(source: &str) -> Vec<String> {
    let file = parse_file(source);
    assert_eq!(file.diagnostics(), [], "{source}");
    let resolution = resolve_quietly(&file);
    assert_eq!(resolution.diagnostics(), [], "{source}");
    let mut found: Vec<_> = file
        .ast()
        .iter()
        .filter_map(|(id, node)| {
            let ExprKind::Name(name) = node.kind else {
                return None;
            };
            let definition = match resolution.definition(id)? {
                Definition::Builtin(_) => return None,
                Definition::Declaration(index) => format!("file {index}"),
                Definition::Prelude(index) => format!("prelude {index}"),
                Definition::Enclosing(index) => format!("enclosing {index}"),
                Definition::Local(id) => file.ast().get(id).unwrap().span.byte_start.to_string(),
            };
            Some((node.span.byte_start, format!("{}: {definition}", name.text)))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, text)| text).collect()
}
/// Lists the diagnostics with the text that each one marks.
fn problems(source: &str) -> Vec<(DiagnosticKind, &str)> {
    let file = parse_file(source);
    resolve_quietly(&file)
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            let span = diagnostic.span;
            (diagnostic.kind, &source[span.byte_start..span.byte_end])
        })
        .collect()
}

#[test]
fn file_names_are_visible_everywhere() {
    assert_eq!(
        uses("const a := b; const b := c(a); const c := x => c(x);"),
        ["b: file 1", "c: file 2", "a: file 0", "c: file 2", "x: 42"]
    );
    assert_eq!(
        uses("type A := B; class B := T => T; instance B(A) := 1;"),
        ["B: file 1", "T: 24", "B: file 1", "A: file 0"]
    );
    assert_eq!(
        uses("type A := T => T; class B := A; instance ∀T. B(A(T));"),
        ["T: 10", "A: file 0", "B: file 1", "A: file 0", "T: 44"]
    );
}

#[test]
fn local_names_start_after_their_definition_and_can_be_hidden() {
    for (source, expected) in [
        ("const f := x => { let x := x; x };", vec!["x: 11", "x: 22"]),
        (
            "const f := x => { { let x := 1; x }; x };",
            vec!["x: 24", "x: 11"],
        ),
        ("const f := x => x => x;", vec!["x: 16"]),
        (
            "const f := x => @{ let y <- x; ret y; };",
            vec!["x: 11", "y: 23"],
        ),
        (
            "const f := match { x => x, y => y };",
            vec!["x: 19", "y: 27"],
        ),
        (
            "const f := { type A := U3; let B := A; B };",
            vec!["A: 18", "B: 31"],
        ),
        ("const a := 1; const f := a => a;", vec!["a: 25"]),
    ] {
        assert_eq!(uses(source), expected, "{source}");
    }
    assert_eq!(
        problems("const f := { let g := x => g(x); { let y := 1; }; y };"),
        [
            (DiagnosticKind::UnknownName, "g"),
            (DiagnosticKind::UnknownName, "y")
        ]
    );
}

#[test]
fn patterns_introduce_every_name_in_them() {
    assert_eq!(
        uses(
            "type P := (x: U3) × (y: U3); const f := (P::new(x := a, y := (b: U3)), c) => a + b + c;"
        ),
        ["P: file 0", "a: 54", "b: 63", "c: 72"]
    );
    // A pattern never refers to an existing name.
    assert_eq!(
        uses("const true := 1; const f := match { true => true, 0 => true };"),
        ["true: 36", "true: file 0"]
    );
}

#[test]
fn types_name_values_for_what_follows() {
    for (source, expected) in [
        (
            "const f: ∀T. T -> T := x => { let y: T := x; y };",
            vec!["T: 12", "T: 12", "T: 12", "x: 25", "y: 36"],
        ),
        (
            "const f: ∀(n: Nat) where n > 0. U(n) := 1;",
            vec!["n: 13", "n: 13"],
        ),
        (
            "const f: (a: U3) -> (b: U3) where b <= a -> U(b) := 1;",
            vec!["b: 21", "a: 10", "b: 21"],
        ),
        (
            "type R := (a: U3) × (b: U3) where a <= b;",
            vec!["a: 11", "b: 22"],
        ),
        (
            "type R := (a: Nat) × ((n: U3) where n < a) × U(a);",
            vec!["n: 24", "a: 11", "a: 11"],
        ),
        (
            "const f := { let g: ∀T. T -> T := x => x; g };",
            vec!["T: 23", "T: 23", "x: 36", "g: 17"],
        ),
    ] {
        assert_eq!(uses(source), expected, "{source}");
    }
    for (source, name) in [
        // Only `∀` reaches the value, and only at the start of the type.
        ("const f: (a: U3) -> U3 := a;", "a"),
        ("const f: U3 -> ∀T. T := T;", "T"),
        ("const f: ∀T. T := 1; const g: T := 1;", "T"),
        // Cases and names inside parentheses aren't values that exist later.
        ("type S := (a: U3) ⨿ (b: U(a));", "a"),
        ("type S := ((n: U3) where n > 0) × U(n);", "n"),
        ("type S := (a: U(a));", "a"),
    ] {
        assert_eq!(
            problems(source),
            [(DiagnosticKind::UnknownName, name)],
            "{source}"
        );
    }
}

#[test]
fn part_and_member_names_are_not_looked_up() {
    assert_eq!(
        uses("const a := (x := 1, y := 2); const b := a.x + a.0; const c := (z: U3) => z.w;"),
        ["a: file 0", "a: file 0", "z: 63"]
    );
}

#[test]
fn builtin_names_need_no_definition() {
    let source = "type A := U × I × U24 × I1 × Unit × Int × Nat × IO;";
    let file = parse_file(source);
    let resolution = resolve(&file);
    let found: Vec<_> = file
        .ast()
        .iter()
        .filter_map(|(id, _)| match resolution.definition(id)? {
            Definition::Builtin(builtin) => Some(builtin),
            _ => None,
        })
        .collect();
    assert_eq!(
        found,
        [
            Builtin::Unsigned,
            Builtin::Signed,
            Builtin::Integer,
            Builtin::Integer,
            Builtin::Unit,
            Builtin::Int,
            Builtin::Nat,
            Builtin::Io,
        ]
    );
    for name in ["U00", "U024", "U2_4", "Ux", "S24", "u24"] {
        let source = format!("const a := {name};");
        assert_eq!(problems(&source), [(DiagnosticKind::UnknownName, name)]);
    }
    // Only integer types with a width are reserved.
    assert_eq!(
        uses("const f := I => I; const Unit := U3; const u := Unit;"),
        ["I: 11", "Unit: file 1"]
    );
}

#[test]
fn the_prelude_is_valid_by_itself() {
    let file = prelude();
    assert_eq!(file.diagnostics(), []);
    let resolution = walk::Resolver::new(file, None, LintLevels::default()).finish();
    assert_eq!(resolution.diagnostics(), []);
}

#[test]
fn prelude_names_can_be_used_and_hidden() {
    assert_eq!(
        uses("const a: Option(Bool) := Option::some(true);"),
        [
            "Option: prelude 3",
            "Bool: prelude 0",
            "Option: prelude 3",
            "true: prelude 1"
        ]
    );
    assert_eq!(
        uses("type Option := U3; const a: Option := 1; const f := true => true;"),
        ["Option: file 0", "true: 52"]
    );
}

#[test]
fn repeated_and_reserved_names_are_reported() {
    use DiagnosticKind::{AlreadyDeclared, RepeatedInPattern, ReservedInteger, UnknownName};
    for (source, expected) in [
        (
            "const a := 1; type A := U3; const a := 2;",
            vec![(AlreadyDeclared, "a")],
        ),
        (
            "type A := U3; class A := T => T;",
            vec![(AlreadyDeclared, "A")],
        ),
        (
            "const f := (a, (b, a)) => a;",
            vec![(RepeatedInPattern, "a")],
        ),
        (
            "const f := { let (a, a) := (1, 2); };",
            vec![(RepeatedInPattern, "a")],
        ),
        ("const U24 := U3;", vec![(ReservedInteger, "U24")]),
        (
            "const f := U3 => { let I5 := U3; };",
            vec![(ReservedInteger, "U3"), (ReservedInteger, "I5")],
        ),
        ("const f: ∀U3. U3 := 1;", vec![(ReservedInteger, "U3")]),
        (
            "const a := b + c if d else e;",
            vec![
                (UnknownName, "b"),
                (UnknownName, "c"),
                (UnknownName, "d"),
                (UnknownName, "e"),
            ],
        ),
    ] {
        assert_eq!(problems(source), expected, "{source}");
    }
    let source = "const a := 1; const a := 2;";
    let resolution = resolve(&parse_file(source));
    assert_eq!(resolution.diagnostics()[0].earlier.unwrap().byte_start, 6);
    assert!(resolution.has_errors());
}

#[test]
fn unused_local_names_are_a_lint() {
    let unused = |source| -> Vec<_> {
        let file = parse_file(source);
        assert_eq!(file.diagnostics(), [], "{source}");
        let resolution = resolve(&file);
        assert!(!resolution.has_errors(), "{source}");
        resolution
            .diagnostics()
            .iter()
            .map(|diagnostic| {
                assert_eq!(diagnostic.kind, DiagnosticKind::Lint(Lint::UnusedName));
                assert_eq!(diagnostic.severity, Severity::Warning);
                diagnostic.span.byte_start
            })
            .collect()
    };
    for (source, expected) in [
        ("const f := x => 1;", vec![11]),
        ("const f := (_x, _) => { let _y := 1; };", vec![]),
        ("const f := (a, Option::some(b: U3)) => b;", vec![12]),
        ("const f := @{ let x <- Option::none(); ret x; };", vec![]),
        // Hiding a name doesn't use it, but its value can.
        ("const f := x => { let x := 1; x };", vec![11]),
        ("const f := x => { let x := x; 1 };", vec![22]),
        // A pattern name that looks like a constant.
        ("const f := match { true => 1, false => 0 };", vec![19, 30]),
        // Only `let` and closures are checked.
        (
            "const f: ∀T. (a: U3) -> U3 := _ => { type A := U3; 1 };",
            vec![],
        ),
        ("type P := (x: U3) × (y: U3);", vec![]),
    ] {
        assert_eq!(unused(source), expected, "{source}");
    }
    let file = parse_file("const f := x => 1;");
    let lints = LintLevels::default().with(Lint::UnusedName, LintLevel::Error);
    assert!(resolve_with_lints(&file, lints).has_errors());
    assert_eq!(resolve_quietly(&file).diagnostics(), []);
}

#[test]
fn values_that_a_plain_block_discards_are_a_lint() {
    let lint = DiagnosticKind::Lint(Lint::DiscardedValue);
    for (source, discarded) in [
        ("const f := (x: U8) => { f(x); x };", vec!["f(x)"]),
        ("const f := (x: U8) => { f(x); };", vec!["f(x)"]),
        (
            "const f := (x: U8) => { { f(x); 1 }; x };",
            vec!["{ f(x); 1 }", "f(x)"],
        ),
        // It doesn't matter whether the types around it are supported yet.
        ("const f: ∀T. T -> T := x => { f(x); x };", vec!["f(x)"]),
        (
            "const f := (x: U8) => @{ let y := { f(x); x }; ret y; };",
            vec!["f(x)"],
        ),
        // Statements in `@{ }` are actions, and `let _` says that the value isn't needed.
        ("const f := (x: IO(U8)) => @{ x; };", vec![]),
        ("const f := (x: U8) => { let _ := f(x); x };", vec![]),
        ("const f := (x: U8) => { ; x };", vec![]),
    ] {
        let resolution = resolve(&parse_file(source));
        let found: Vec<_> = resolution
            .diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.kind == lint)
            .map(|diagnostic| &source[diagnostic.span.byte_start..diagnostic.span.byte_end])
            .collect();
        assert_eq!(found, discarded, "{source}");
    }
    let file = parse_file("const a := { 1; 2 };");
    let error = LintLevels::default().with(Lint::DiscardedValue, LintLevel::Error);
    assert!(resolve_with_lints(&file, error).has_errors());
    let off = LintLevels::default().with(Lint::DiscardedValue, LintLevel::Off);
    assert_eq!(resolve_with_lints(&file, off).diagnostics(), []);
}

#[test]
fn files_with_syntax_errors_are_still_resolved() {
    for (source, expected) in [
        ("const a := ; const b := a + c", vec!["c"]),
        (
            "const f := x + 1 => y; const := z; instance := w;",
            vec!["x", "y", "z", "w"],
        ),
        ("const f := match x { a => b", vec!["b"]),
    ] {
        let names: Vec<_> = problems(source).into_iter().map(|(_, name)| name).collect();
        assert_eq!(names, expected, "{source}");
    }
}

#[test]
fn the_example_program_only_misses_foreign_names() {
    let examples = include_str!("../../docs/lite-syntax-examples.md");
    let source = examples.split("```ogre\n").nth(1).unwrap();
    let source = source.split("```").next().unwrap();
    let mut missing = problems(source);
    missing.sort_by_key(|(_, name)| *name);
    missing.dedup();
    let expected = ["Text", "print", "print_blank", "read_number", "show"];
    assert_eq!(
        missing,
        expected.map(|name| (DiagnosticKind::UnknownName, name))
    );
}

#[test]
fn deep_and_long_files_do_not_exhaust_the_stack_or_time() {
    let options = ParseOptions {
        max_depth: NonZeroUsize::new(30_000).unwrap(),
        max_nodes: NonZeroUsize::new(1_000_000).unwrap(),
        ..ParseOptions::default()
    };
    let many: Vec<_> = (0..20_000_u32).map(|i| format!("x{i}")).collect();
    for value in [
        format!("0{}", " + a".repeat(20_000)),
        format!("U3{}", " where a".repeat(20_000)),
        format!("{}a", "x => ".repeat(20_000)),
        format!("{}a{}", "(".repeat(20_000), ")".repeat(20_000)),
        format!("{}a", "(x: U3) -> ".repeat(20_000)),
        format!("({}) => a", many.join(", ")),
    ] {
        let source = format!("const a := {value};");
        let file = parse_file_with_options(&source, options);
        assert_eq!(file.diagnostics(), []);
        assert_eq!(resolve_quietly(&file).diagnostics(), []);
        assert!(!resolve(&file).has_errors());
    }
}

#[test]
fn local_names_have_a_kind() {
    let source =
        "const f: ∀T. ∀(n: Nat). (a: U(n)) × T -> T := (b, c) => { let d := b; type E := U8; c };
        const g: (h: U8) where h > 1 -> U8 := (i: U8) => i; const P := (j: U8) × (k: U8);
        const S := (l: U8) ⨿ (m: U8);";
    let file = parse_file(source);
    let resolution = resolve(&file);
    let mut found: Vec<_> = file
        .ast()
        .iter()
        .filter_map(|(id, node)| {
            let kind = resolution.local(id)?;
            let text = &source[node.span.byte_start..node.span.byte_end];
            Some((node.span.byte_start, text, kind))
        })
        .collect();
    found.sort_by_key(|(start, ..)| *start);
    let found: Vec<_> = found
        .into_iter()
        .map(|(_, text, kind)| (text, kind))
        .collect();
    assert_eq!(
        found,
        [
            ("T", LocalKind::Quantified),
            ("n", LocalKind::Quantified),
            ("a", LocalKind::Part),
            ("b", LocalKind::Parameter),
            ("c", LocalKind::Parameter),
            ("d", LocalKind::Variable),
            ("E", LocalKind::Type),
            ("h", LocalKind::Argument),
            ("i", LocalKind::Parameter),
            ("j", LocalKind::Part),
            ("k", LocalKind::Part),
        ]
    );
}
