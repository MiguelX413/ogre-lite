use super::*;
use parser::parse_file;
use resolver::resolve;
use std::fmt::Write;

/// The text that each problem marks, with its message.
fn problems(source: &str) -> Vec<(String, usize)> {
    let file = parse_file(source);
    assert!(!file.has_errors(), "{source}: {:?}", file.diagnostics());
    check(&file, &resolve(&file))
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.severity == syntax::Severity::Error)
        .map(|diagnostic| (diagnostic.kind.to_string(), diagnostic.span.byte_start))
        .collect()
}
#[track_caller]
fn assert_proven(functions: &[&str]) {
    for function in functions {
        let source = format!("const f := {function};");
        assert_eq!(problems(&source), [], "{source}");
    }
}
#[track_caller]
fn assert_unproven(functions: &[&str]) {
    for function in functions {
        let source = format!("const f := {function};");
        let problems = problems(&source);
        assert_eq!(problems.len(), 1, "{source}: {problems:?}");
        assert!(
            problems[0].0.contains("could") || problems[0].0.contains("can't be proven"),
            "{source}: {problems:?}"
        );
    }
}

#[test]
fn conditions_prove_what_follows_them() {
    assert_proven(&[
        "(n: U24) => if n != 0 then 100 / n else 0",
        "(n: U24) => if n == 0 then 0 else 100 / n",
        "(n: U24) => if !(n == 0) then 100 / n else 0",
        "(a: U24) => (n: U24) => n != 0 && a / n > 1",
        "(a: U24) => (n: U24) => n == 0 || a / n > 1",
        "(a: Nat) => (b: Nat) => if a >= b then Nat::from(a - b) else Nat::from(b - a)",
        "(a: U8) => (b: U8) => if a < b then 100 / b else 0",
        "(n: U8) => if 3 < n < 9 then 100 / (n - 3) else 1",
        "(n: U8) => if n == 0 then 0 else if n == 1 then 1 else 100 / (n - 1)",
        "(p: U8 × U8) => { let (a, b) := p; if p.1 > 0 then a / b else 0 }",
        "(n: I8) => if n > 0 && n < 8 then U3::from(n) else 0",
        "(a: Option(U8)) => @{ let x <- a; let y <- if x != 0 then Option::some(9 / x) else a; ret y; }",
    ]);
    assert_unproven(&[
        "(n: U24) => if n != 1 then 100 / n else 0",
        "(n: U24) => if n != 0 then 0 else 100 / (n + 0)",
        "(n: U24) => { let m := if n != 0 then n else 5; let k := 100 / m; k / n }",
        "(a: U24) => (n: U24) => n != 0 || a / n > 1",
        "(a: U24) => (n: U24) => a / n > 1 && n != 0",
        "(a: Nat) => (b: Nat) => { claim if a > 0 then a - b >= 0 else true; }",
    ]);
    // Only a condition says something. The patterns of a `match` don't.
    assert_unproven(&["match { (0: U8) => 0, n => 100 / n }"]);
}

#[test]
fn results_wrap_around_in_proofs() {
    assert_proven(&[
        "(a: U8) => (b: U8) => { claim (a + b) - b == a; }",
        "(a: U8) => (b: U8) => if b <= a then { claim a - b <= a; }  else ()",
        // The usual test for overflow.
        "(a: U8) => (b: U8) => if a + b >= a then U8::from(Int::from(a) + Int::from(b)) else 0",
        "(n: I8) => if n != -128 then { claim (n < 0) == (-n > 0); } else ()",
        "(n: U8) => { claim ~n == 255 - n; claim ~(~n) == n; }",
        "(n: U24) => if n < 256 then { claim U8::wrapping_from(n) == U8::from(n); } else ()",
        "(n: Int) => { claim n + 1 > n; claim 2 * n != 2 * n + 1; }",
    ]);
    assert_unproven(&[
        "(n: U8) => { claim n + 1 > n; }",
        "(n: I8) => { claim -n != n || n == 0; }",
        "(a: U8) => (b: U8) => { claim a - b <= a; }",
        "(n: U8) => if n >= 200 then 100 / (n + 56) else 0",
    ]);
}

#[test]
fn proofs_follow_names_and_calls() {
    assert_proven(&[
        "(n: U8) => { let d := if n == 0 then 1 else n; 100 / d }",
        "(n: U8) => { let is_safe := n > 4; if is_safe then 100 / (n - 4) else 0 }",
        "(n: U24) => { let below := top => (n: U24) => n < top; if below(8)(n) then U3::from(n) else 0 }",
        "(f: U8 -> U8) => (x: U8) => if f(x) > 2 then 9 / f(x) else 0",
        "(f: U8 -> Bool) => (x: U8) => if f(x) then { claim f(x); } else { claim !f(x); }",
        "(n: U8) => U7::from(n / 2) + U7::from(n % 100)",
        "(a: U8) => (b: U8) => if a * b != 0 then 1 / (a * b) else 0",
        "(o: Option(U8)) => {
            let d := match { Option::none() => 1, Option::some(n) => n }(o);
            if d != 0 then 100 / d else 0
        }",
    ]);
    assert_unproven(&[
        "(f: U8 -> U8) => (x: U8) => if f(x) > 2 then 9 / f(x + 1) else 0",
        // The two names hold the results of different calls.
        "(o: Option(U8)) => (p: Option(U8)) => {
            let get := match { Option::none() => 1, Option::some(n) => n };
            let a: U8 := get(o);
            let b: U8 := get(p);
            if a != 0 then 100 / b else 0
        }",
    ]);
    let source = "const is_even: U8 -> Bool := n => if n == 0 then true else !is_even(n - 1);
        const f: U8 -> Unit := n => if n == 4 then { claim is_even(n); } else ();";
    assert_eq!(problems(source), []);
    let source = "const f: U8 -> Bool := n => f(n + 1) || f(n + 2);
        const g: U8 -> Unit := n => { claim f(n); };";
    assert_eq!(problems(source).len(), 1);
}

#[test]
fn claims_hold_for_the_rest_of_a_block() {
    assert_proven(&[
        "(n: U8) => if n > 5 then { claim n != 0; claim n + 1 > 1 || n == 255; } else ()",
        "(n: U8) => if n > 5 then @{ claim n > 4; let _ <- Option::some(9 / n); } else @{ }",
    ]);
    // One that can't be proven is only reported once.
    assert_unproven(&["(n: U8) => { claim n != 0; 100 / n }"]);
    assert_unproven(&["(n: U8) => { let m: U8 := { claim n < 255; 1 }; m }"]);
    let source = "const f: U8 -> U8 := n => { { claim n == n; }; 100 / n };";
    assert_eq!(problems(source).len(), 1);
    let source = "const f: Unit -> Unit := _ => { claim 1 > 2; };";
    assert_eq!(problems(source), [("this claim is false".to_owned(), 38)]);
}

#[test]
fn calls_make_their_promises_known() {
    let functions = "
const use_it: (f: U8 -> U8) -> (proof: (x: U8) -> Unit where f(x) < x) -> U8 -> Unit := ";
    for (body, problems_found) in [
        ("f => proof => x => { proof(x); claim f(x) < x; }", 0),
        (
            "f => proof => x => { let _ := proof(x); claim f(x) < x; }",
            0,
        ),
        (
            "f => proof => x => { let () := proof(x); claim f(x) < x; }",
            0,
        ),
        (
            "f => proof => x => { let a := proof(x); claim f(x) < x; a }",
            0,
        ),
        ("f => proof => x => @{ proof(x); claim f(x) < x; }", 1),
        // Each call only says something about its own argument, and only after it.
        ("f => proof => x => { proof(x + 1); claim f(x) < x; }", 1),
        ("f => proof => x => { claim f(x) < x; proof(x); }", 1),
        ("f => proof => x => { { proof(x); }; claim f(x) < x; }", 1),
        (
            "f => proof => x => { proof(x); proof(f(x)); claim f(f(x)) < x - 1; }",
            0,
        ),
    ] {
        let source = format!("{functions} {body};");
        assert_eq!(
            problems(&source).len(),
            problems_found,
            "{source}: {:?}",
            problems(&source)
        );
    }
}

#[test]
fn blocks_without_a_value_can_be_proofs() {
    let source = "const f: (n: U8) where n > 4 -> Unit where n != 0 := n => { claim n > 1; };
        const g: (n: U8) -> Unit where n != 0 := n => { claim n == n; };";
    let found = problems(source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.contains("might not meet"), "{found:?}");
    assert!(found[0].1 > source.find("const g").unwrap());
}

#[test]
fn conditions_in_generic_types_use_the_classes_of_their_names() {
    // `f` is given proofs that nothing here could find by itself.
    let known = "const f: (same: ∀T where T is Eq. (x: T) -> Unit where x == x)
        -> (zero: ∀T where T is Add && T is Eq. (x: T) -> Unit where x + T::zero == x)
        -> (first: ∀T where T is Ord. (x: T) -> Unit where x <= x) ->";
    for (ty, body, problems_found) in [
        (
            "∀T where T is Eq. (x: T) -> Unit where x == x",
            "_ => ()",
            1,
        ),
        (
            "∀T where T is Eq. (x: T) -> Unit where x == x",
            "x => { same(x); }",
            0,
        ),
        (
            "∀T where T is Eq. (x: T) -> Unit where (x, x) == (x, x)",
            "x => same(x)",
            0,
        ),
        // `Ord` needs `Eq`.
        ("∀T where T is Ord. (x: T) -> Unit where x == x", "same", 0),
        (
            "∀T where T is Ord. (x: T) -> (y: T) where x <= y -> Unit where !(x > y)",
            "_ => _ => ()",
            0,
        ),
        (
            "∀T where T is Ord. (x: T) -> (y: T) where x <= y -> Unit where y <= x",
            "_ => _ => ()",
            1,
        ),
        (
            "∀T where T is Ord. (a: T) -> (b: T) ~> (m: T) where b <= m",
            "a => b => { first(b); if b <= a then a else b }",
            0,
        ),
        (
            "∀T where T is Ord. (a: T) -> (b: T) ~> (m: T) where b <= m",
            "a => b => if b <= a then a else b",
            1,
        ),
        (
            "∀(n: Nat). (x: U(n)) -> (y: U(n)) where x < y -> Unit where x != y",
            "_ => _ => ()",
            0,
        ),
        ("(x: U8 × U8) -> Unit where x + x == x", "x => ()", 1),
        ("(x: U8) -> Unit where x + 0 == x", "zero", 0),
    ] {
        let source = format!("{known} {ty} := same => zero => first => {body};");
        let found = problems(&source);
        assert_eq!(found.len(), problems_found, "{source}: {found:?}");
    }
    // The class is only known after its condition.
    assert_eq!(
        problems("const f: ∀T. (x: T) -> Unit where x == x := _ => ();").len(),
        1
    );
    let source = "const f: (∀T where T is Eq. (x: T) -> Unit where x == x) -> ∀T. (x: T) -> Unit where x == x := _ => _ => ();";
    assert_eq!(problems(source).len(), 1);
}

/// Proofs about these are in the tests below.
const NUMBERS: &str = "
    type Nats := (zero: Unit) ⨿ (next: Box(Nats));
    instance Eq(Nats);
    const plus: Nats -> Nats ~> Nats := match {
        Nats::zero() => b => b,
        Nats::next(Box::new(a)) => b => Nats::next(Box::new(plus(a)(b))),
    };
    type Tree := (leaf: U8) ⨿ (node: Box(Tree) × Box(Tree));
    instance Eq(Tree);
    const mirror: Tree -> Tree := match {
        Tree::leaf(n) => Tree::leaf(n),
        Tree::node(Box::new(a), Box::new(b)) => Tree::node(Box::new(mirror(b)), Box::new(mirror(a))),
    };
    const fine: U8 -> Unit where 1 == 1 := _ => ();
    const Fact := Unit where 1 == 1;";

#[test]
fn proofs_can_call_themselves_with_something_smaller() {
    for source in [
        "const f: (a: Nats) -> Unit where plus(a)(Nats::zero()) == a := match {
            Nats::zero() => (), Nats::next(Box::new(a)) => { f(a); } };",
        "const f: (t: Tree) -> Unit where mirror(mirror(t)) == t := match {
            Tree::leaf(_) => (), Tree::node(Box::new(a), Box::new(b)) => { f(a); f(b); } };",
        // Any argument will do, if it is the same one every time.
        "const f: Nats -> Nats -> Fact := a => match {
            Nats::zero() => (), Nats::next(Box::new(b)) => { f(Nats::next(Box::new(a)))(b); f(a)(b) } };",
        "const f: Nats × Nats -> Fact := (a, b) => match { Nats::zero() => (), Nats::next(Box::new(c)) => f(b, c) }(b);",
        "const f: Tree -> Fact := match {
            Tree::leaf(_) => (), Tree::node(both) => { let (Box::new(a), Box::new(b)) := both; f(a); f(b) } };",
        "const f: Tree -> Tree -> Fact := a => b => match {
            (Tree::node(Box::new(c), _), Tree::node(Box::new(d), _)) => f(c)(d), _ => () }(a, b);",
        // Numbers need a proof.
        "const f: Nat -> Fact := n => if n == 0 then () else f(Nat::from(n - 1));",
        "const f: U8 -> U8 -> Fact := n => m => if n == 0 then () else f(n / 2)(m + 1);",
        "const f: U8 × U8 -> Fact := (n, m) => if n > 9 then f(n - 9, m) else ();",
        "const f: Int -> Fact := n => if n > 5 then f(n - 6) else ();",
        // Other functions in the file, and those that are given, are fine if they end.
        "const f: Nats -> Fact := a => { let b := plus(a)(a); fine(3) };",
        "const f: (U8 -> Fact) -> (U8 -> U8) -> U8 -> Unit := p => g => x => { p(g(x)); };",
        "const f: ∀T. (T -> T) -> (T -> Fact) -> T -> Unit := g => p => x => { p(g(x)); };",
        // Only proofs have to end.
        "const f: U8 -> U8 := x => { fine(x); f(x) };",
    ] {
        let source = format!("{NUMBERS} {source}");
        assert_eq!(problems(&source), [], "{source}");
    }
}

#[test]
fn proofs_that_might_not_end_are_an_error() {
    let own = "this might never end";
    for (source, message) in [
        ("const f: U8 -> Fact := x => f(x);", own),
        (
            "const f: Nats -> Fact := a => f(Nats::next(Box::new(a)));",
            own,
        ),
        (
            "const f: U8 -> Fact := n => if n == 255 then () else f(n + 1);",
            own,
        ),
        (
            "const f: Int -> Fact := n => if n == 0 then () else f(n - 1);",
            own,
        ),
        // A different argument gets smaller each time, so neither has to run out.
        (
            "const f: Nats -> Nats -> Fact := a => b => match {
                (Nats::next(Box::new(c)), _) => f(c)(Nats::next(Box::new(b))),
                (_, Nats::next(Box::new(c))) => f(Nats::next(Box::new(a)))(c),
                _ => () }(a, b);",
            own,
        ),
        (
            "const f: U8 -> Fact := x => { let again := f; again(x) };",
            own,
        ),
        (
            "const f: U8 -> Fact := x => g(x); const g: U8 -> Fact := x => f(x);",
            "`g` might never end",
        ),
        (
            "const loops: U8 -> (n: U8) where n > 9 := x => loops(x);
            const f: U8 -> U8 := x => { fine(loops(x)); x };",
            "`loops` might never end",
        ),
        (
            "const loops: U8 -> (n: U8) where n > 9 := x => loops(x);
            const between: U8 -> U8 := x => loops(x);
            const f: U8 -> Fact := x => { let y := between(x); fine(y) };",
            "`between` might never end",
        ),
        // Whoever calls these could give them a function that never ends.
        (
            "const f: (U8 -> (n: U8) where n > 9) -> U8 -> Unit := g => x => { fine(g(x)); };",
            "`g` might never end",
        ),
        (
            "const f: ∀T. (U8 -> T) -> (T -> Fact) -> Unit := g => p => { p(g(1)); };",
            "`g` might never end",
        ),
        (
            "type Loop := (run: Loop -> Fact); const f: Loop -> Fact := l => l.run(l);",
            "a function in `Loop` takes a `Loop`",
        ),
        (
            "const To: $ -> $ := T => T -> Fact; type Loop := (run: To(Loop)); const f: Loop -> Unit := l => { l.run(l); };",
            "`l` might never end",
        ),
    ] {
        let source = format!("{NUMBERS} {source}");
        let found = problems(&source);
        assert!(
            !found.is_empty() && found[0].0.contains(message),
            "{source}: {found:?}"
        );
    }
}

#[test]
fn proofs_end_through_instances_too() {
    let classes = "
        type Tree := (leaf: U8) ⨿ (node: Box(Tree) × Box(Tree));
        const Fact := Unit where 1 == 1;
        class Good: $ -> $ := T => (size: T -> U8) × (proof: T -> Fact);
        const lemma: ∀T where T is Good. T -> Fact := x => T::proof(x);
        instance Good(U8) := (size := n => n, proof := _ => ());";
    for (source, message) in [
        (
            "instance Good(Tree) := (size := _ => 1, proof := match {
                Tree::leaf(n) => U8::proof(n), Tree::node(Box::new(a), Box::new(b)) => { Tree::proof(a); Good(Tree)::proof(b) } });",
            None,
        ),
        ("instance Good(Tree) := (size := t => Tree::size(t), proof := _ => ());", None),
        ("const f: U8 -> Fact := lemma;", None),
        (
            "instance Good(Tree) := (size := _ => 1, proof := t => Tree::proof(t));",
            Some("this might never end"),
        ),
        // The proof is an argument of its own proof.
        (
            "instance Good(Tree) := (size := _ => 1, proof := t => lemma(t));",
            Some("`lemma` might never end"),
        ),
        (
            "instance Good(Tree) := (size := t => Tree::size(t), proof := _ => ());
            const f: Tree -> Unit := t => { lemma(t); };",
            Some("`lemma` might never end"),
        ),
        // Nothing says that the `make` of every instance ends.
        (
            "class Made: $ -> $ := T => (make: U8 -> T) × (check: T -> Fact);
            const f: ∀T where T is Made. T -> Unit := _ => { T::check(T::make(1)); };",
            Some("`make` might never end"),
        ),
        (
            "class Made: $ -> $ := T => (make: U8 -> T) × (check: T -> Fact);
            const f: ∀T where T is Made. T -> Fact := _ => T::check(T::make(1));",
            None,
        ),
        (
            "const f: ∀T where T is Add && T is Good. T -> Unit := x => { T::proof(x + x); };",
            None,
        ),
        (
            "instance Add(Tree) := ((+) := a => b => match {
                (Tree::leaf(x), Tree::leaf(y)) => Tree::leaf(x + y),
                (Tree::node(Box::new(x), Box::new(y)), Tree::node(Box::new(z), Box::new(w))) => Tree::node(Box::new(x + z), Box::new(y + w)),
                (x, _) => x }(a, b), zero := Tree::leaf(0));
            const f: Tree -> Fact := t => lemma(Tree::size(t + t)); instance Good(Tree) := (size := _ => 1, proof := _ => ());",
            None,
        ),
        (
            "instance Add(Tree) := ((+) := a => b => b + a, zero := Tree::leaf(0));
            const f: Tree -> Fact := t => lemma(Tree::size(t + t)); instance Good(Tree) := (size := _ => 1, proof := _ => ());",
            Some("`(+)` might never end"),
        ),
    ] {
        let source = format!("{classes} {source}");
        let found = problems(&source);
        match message {
            None => assert_eq!(found, [], "{source}"),
            Some(message) => assert!(
                found.len() == 1 && found[0].0.contains(message),
                "{source}: {found:?}"
            ),
        }
    }
}

#[test]
fn anything_is_proven_where_the_code_cannot_be_reached() {
    assert_proven(&[
        "(n: U8) => if n < 3 && n > 5 then { claim 1 == 2; n } else 1",
        "(n: U8) => if n != n then { let m: (m: U8) where m > 9 := 3; m } else 1",
    ]);
}

/// A class whose laws are about its own operation, and the ways to define it below.
const SAME: &str = "
    class Same: $ -> $ := T => (same: T -> T ~> Bool)
        × (reflexive: (x: T) -> Unit where T::same(x)(x))
        × (symmetric: (a: T) -> (b: T) where T::same(a)(b) -> Unit where T::same(b)(a));";

#[test]
fn instances_prove_the_laws_of_their_class() {
    let easy = "reflexive := _ => (), symmetric := _ => _ => ()";
    for (source, problem) in [
        (
            format!("instance Same(U8) := (same := a => b => a == b, {easy});"),
            None,
        ),
        (
            format!("instance Same(U8) := (same := _ => _ => false, {easy});"),
            Some("this doesn't meet the condition of `Unit where T::same(x)(x)`"),
        ),
        (
            format!("instance Same(U8) := (same := a => b => a <= b, {easy});"),
            Some("this might not meet the condition of `Unit where T::same(b)(a)`"),
        ),
        // Different values can count as the same.
        (
            format!("instance Same(Int) := (same := a => b => a % 2 == b % 2, {easy});"),
            None,
        ),
        (
            "instance Same(U8) := (same := a => b => a == b, reflexive := _ => ());".to_owned(),
            Some("this instance needs a `symmetric`"),
        ),
        // The laws of the type inside help with those of the one around it.
        (
            "type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
            instance ∀A where A is Same. Same(List(A)) := (
                same := match {
                    List::empty() => match { List::empty() => true, _ => false },
                    List::more(a, Box::new(rest)) => match {
                        List::more(b, Box::new(others)) => A::same(a)(b) && List(A)::same(rest)(others),
                        _ => false,
                    },
                },
                reflexive := match {
                    List::empty() => (),
                    List::more(a, Box::new(rest)) => { A::reflexive(a); List(A)::reflexive(rest); },
                },
                symmetric := match {
                    List::empty() => match { List::empty() => () },
                    List::more(a, Box::new(rest)) => match {
                        List::more(b, Box::new(others)) => { A::symmetric(a)(b); List(A)::symmetric(rest)(others); },
                    },
                },
            );"
            .to_owned(),
            None,
        ),
        (
            "type Box: $ -> $ := T => T;
            instance ∀A where A is Same. Same(Box(A)) := (
                same := match { Box::new(a) => match { Box::new(b) => A::same(a)(b) } },
                reflexive := _ => (),
                symmetric := match { Box::new(a) => match { Box::new(b) => A::symmetric(a)(b) } },
            );"
            .to_owned(),
            Some("this might not meet the condition of `Unit where T::same(x)(x)`"),
        ),
        // A law can't rely on itself.
        (
            "instance Same(U8) := (same := a => b => a <= b, reflexive := _ => (),
                symmetric := a => b => Same(U8)::symmetric(a)(b));"
                .to_owned(),
            Some("this might never end"),
        ),
    ] {
        let source = format!("{SAME} {source}");
        let found: Vec<_> = problems(&source).into_iter().map(|(text, _)| text).collect();
        match problem {
            None => assert_eq!(found, [""; 0], "{source}"),
            Some(problem) => assert!(
                found.len() == 1 && found[0].starts_with(problem),
                "{source}: {found:?}"
            ),
        }
    }
}

#[test]
fn laws_can_be_used_wherever_the_class_is_known() {
    for (source, problems_found) in [
        ("const f: ∀T where T is Same. (x: T) -> Unit where T::same(x)(x) := x => T::reflexive(x);", 0),
        ("const f: ∀T where T is Same. (x: T) -> Unit where T::same(x)(x) := _ => ();", 1),
        (
            "const f: ∀T where T is Same. T -> T ~> Unit := a => b =>
                if T::same(a)(b) then { T::symmetric(a)(b); claim T::same(b)(a); } else ();",
            0,
        ),
        (
            "const f: ∀T where T is Same. T -> T ~> Unit := a => b => { T::symmetric(a)(b); };",
            1,
        ),
        (
            "type Word := U8; instance Same(Word);
            instance Same(U8) := (same := a => b => a == b, reflexive := _ => (), symmetric := _ => _ => ());
            const f: (w: Word) -> Unit where Word::same(w)(w) := Word::reflexive;",
            0,
        ),
    ] {
        let source = format!("{SAME} {source}");
        let found = problems(&source);
        assert_eq!(found.len(), problems_found, "{source}: {found:?}");
    }
}

#[test]
fn classes_can_name_their_operations_in_laws() {
    let classes = "
        class Equal: $ -> $ := T => ((==): &T -> &T -> Bool) × (reflexive: (x: &T) -> Unit where x == x);
        class Less: (T: $) where T is Equal -> $ := T =>
            (less: T -> T ~> Bool) × (equal: (a: T) -> (b: T) where a == b -> Unit where less(a)(b));
        type Mod := Int;
        const same: &Mod -> &Mod -> Bool := match { Mod::new(a) => match { Mod::new(b) => Int::clone(a) % 2 == Int::clone(b) % 2 } };
        instance Equal(Mod) := ((==) := same, reflexive := _ => ());";
    for (source, problem) in [
        (
            "const f: (a: Mod) -> Unit where a == a := x => Mod::reflexive(&x);
            const g: ∀T where T is Equal. (a: T) -> Unit where a == a := x => { T::reflexive(&x); };
            const h: ∀T where T is Less. (a: T) -> (b: T) where a == b -> Unit where T::less(a)(b) :=
                a => b => T::equal(a)(b);",
            None,
        ),
        (
            "instance Less(Mod) := (
                less := match { Mod::new(a) => match { Mod::new(b) => a % 2 <= b % 2 } }, equal := _ => _ => ());",
            None,
        ),
        (
            "instance Less(Mod) := (
                less := match { Mod::new(a) => match { Mod::new(b) => a <= b } }, equal := _ => _ => ());",
            Some("this might not meet the condition of `Unit where less(a)(b)`"),
        ),
        // The laws of `Less` are only known for the `Equal` of the same type.
        (
            "type Outer := Mod; instance Equal(Outer); instance Less(Outer);
            instance Less(Mod) := (less := _ => _ => true, equal := _ => _ => ());",
            None,
        ),
        (
            "type Outer := Mod; instance Less(Outer);
            instance Equal(Outer) := ((==) := _ => _ => true, reflexive := _ => ());
            instance Less(Mod) := (less := _ => _ => true, equal := _ => _ => ());",
            Some("`Less` has laws that can be about `Equal`"),
        ),
    ] {
        let source = format!("{classes} {source}");
        let found: Vec<_> = problems(&source).into_iter().map(|(text, _)| text).collect();
        match problem {
            None => assert_eq!(found, [""; 0], "{source}"),
            Some(problem) => assert!(
                found.len() == 1 && found[0].starts_with(problem),
                "{source}: {found:?}"
            ),
        }
    }
}

#[test]
fn impossible_cases_can_be_left_out() {
    for source in [
        "const f: (n: U1) where n != 0 -> U8 := match { 1 => 5 };",
        "const f: Below(3) -> U8 := match { 0 => 5, 2 => 7, 1 => 6 };",
        "const f: (n: Int) where 5 <= n <= 6 -> U8 := match { 5 => 1, 6 => 2 };",
        "const f: Option(Below(2)) -> U8 := match { Option::none() => 9, Option::some(0) => 1, Option::some(1) => 2 };",
        "type Pair := (a: U1) × (b: U1) where a <= b;
         const f: Pair -> U8 := match { Pair::new((a := 0, b := _)) => 1, Pair::new((a := 1, b := 1)) => 2 };",
        "const f: (o: U1 ⨿ U1) where match { (U1 ⨿ U1)::0(_) => true, (U1 ⨿ U1)::1(_) => false }(o) -> U8
            := match { (U1 ⨿ U1)::0(n) => U8::from(n) };",
        "const f: (a: Positive) × (b: Below(2)) where a <= b -> U8 := match { (a := 1, b := 1) => 2 };",
        "const one: Below(3) -> U8 := n => if n == 0 then 0 else match { 1 => 5, 2 => 6, 0 => 7 }(n);",
    ] {
        assert_constraint_problems(source, &[]);
    }
    for (source, example) in [
        ("const f: NonZero -> U8 := match { 1 => 5 };", "2"),
        ("const f: Below(3) -> U8 := match { 0 => 5, 1 => 6 };", "2"),
        // The numbers near 0 don't meet the condition.
        (
            "const f: (n: U8) where n > 100 -> U8 := match { 101 => 5 };",
            "102",
        ),
        (
            "const f: (n: Int) where n < 0 -> U8 := match { -1 => 5 };",
            "-2",
        ),
        (
            "const f: (a: U1) × (b: U1) where a <= b -> U8 := match { (a := 0, b := 0) => 2, (a := 1, b := _) => 1 };",
            "(a := 0, b := 1)",
        ),
        (
            "const f: Option(NonZero) -> U8 := match { Option::some(n) => n };",
            "Option::none()",
        ),
        // An example has to be possible, whatever its other parts are.
        (
            "type P := (a: U2) × (b: (b: U2) where b <= a) × (c: (c: U2) where c < b);
            const f: P -> U8 := match { P::new((a := _, b := 1, c := 0)) => 1, P::new((a := 3, b := _, c := _)) => 2 };",
            "P::new(a := 2, b := 2, c := _)",
        ),
        // A condition that can't be decided doesn't rule anything out.
        (
            "const f: (n: U8) where n * n != 4 -> U8 := match { 0 => 1, 1 => 2 };",
            "3",
        ),
    ] {
        assert_constraint_problems(source, &[&format!("nothing covers `{example}`")]);
    }
    let source = "const f: (n: U1) where n != 0 -> U8 := match { 1 => 5, 0 => 6 };";
    let file = parse_file(source);
    let checked = check(&file, &resolve(&file));
    let [warning] = checked.diagnostics() else {
        panic!("{:?}", checked.diagnostics());
    };
    let lint = DiagnosticKind::Lint(syntax::Lint::UnreachableClosure);
    assert_eq!(warning.kind, lint);
    assert_eq!(&source[warning.span.byte_start..warning.span.byte_end], "0");
}

/// Makes programs, and works out what they do.
struct Random {
    state: u64,
    signed: bool,
}

enum Expression {
    Number(i32),
    Name(usize),
    Binary(&'static str, Box<[Expression; 2]>),
    If(Box<[Expression; 3]>),
    Not(Box<Expression>),
}

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.state ^= self.state << 13_u32;
        self.state ^= self.state >> 7_u32;
        self.state ^= self.state << 17_u32;
        usize::try_from(self.state % u64::try_from(limit).unwrap()).unwrap()
    }
    fn literal(&mut self) -> i32 {
        let number = i32::try_from(self.below(8)).unwrap();
        if self.signed { number - 4 } else { number }
    }
    fn number(&mut self, depth: usize) -> Expression {
        match self.below(if depth == 0 { 3 } else { 9 }) {
            0 => Expression::Number(self.literal()),
            1 | 2 => Expression::Name(self.below(2)),
            3 => Expression::If(Box::new([
                self.condition(depth - 1),
                self.number(depth - 1),
                self.number(depth - 1),
            ])),
            4 => {
                let op = ["/", "%"][self.below(2)];
                let divisor = i32::try_from(1 + self.below(3)).unwrap();
                let sides = [self.number(depth - 1), Expression::Number(divisor)];
                Expression::Binary(op, Box::new(sides))
            }
            _ => {
                let op = ["+", "-", "*"][self.below(3)];
                let sides = [self.number(depth - 1), self.number(depth - 1)];
                Expression::Binary(op, Box::new(sides))
            }
        }
    }
    fn condition(&mut self, depth: usize) -> Expression {
        match self.below(if depth == 0 { 3 } else { 6 }) {
            3 => Expression::Not(Box::new(self.condition(depth - 1))),
            4 | 5 => {
                let op = ["&&", "||"][self.below(2)];
                let sides = [self.condition(depth - 1), self.condition(depth - 1)];
                Expression::Binary(op, Box::new(sides))
            }
            _ => {
                let op = ["<", "<=", ">", ">=", "==", "!="][self.below(6)];
                let depth = depth.saturating_sub(1);
                let mut sides = [self.number(depth), self.number(depth)];
                // Without a name, both sides would be an `Int`.
                if !sides.iter().any(Expression::has_type) {
                    sides[0] = Expression::Name(0);
                }
                Expression::Binary(op, Box::new(sides))
            }
        }
    }
}

impl Expression {
    /// Whether something in a number decides its type.
    fn has_type(&self) -> bool {
        match self {
            Self::Number(_) | Self::Not(_) => false,
            Self::Name(_) => true,
            Self::Binary(_, sides) => sides.iter().any(Self::has_type),
            Self::If(parts) => parts[1..].iter().any(Self::has_type),
        }
    }
    fn write(&self, text: &mut String) {
        match self {
            Self::Number(number) => write!(text, "{number}").unwrap(),
            Self::Name(name) => text.push_str(["a", "b"][*name]),
            Self::Binary(op, sides) => {
                text.push('(');
                sides[0].write(text);
                write!(text, " {op} ").unwrap();
                sides[1].write(text);
                text.push(')');
            }
            Self::If(parts) => {
                for (word, part) in ["(if ", " then ", " else "].into_iter().zip(&**parts) {
                    text.push_str(word);
                    part.write(text);
                }
                text.push(')');
            }
            Self::Not(inner) => {
                text.push('!');
                inner.write(text);
            }
        }
    }
    /// The value with three bits, or 0 and 1 for `false` and `true`.
    fn evaluate(&self, names: [i32; 2], signed: bool) -> i32 {
        match self {
            Self::Number(number) => *number,
            Self::Name(name) => names[*name],
            Self::Binary(op, sides) => {
                let [left, right] = [0, 1].map(|side: usize| sides[side].evaluate(names, signed));
                let result = match *op {
                    "+" => left + right,
                    "-" => left - right,
                    "*" => left * right,
                    "/" => left / right,
                    "%" => left % right,
                    "<" => return i32::from(left < right),
                    "<=" => return i32::from(left <= right),
                    ">" => return i32::from(left > right),
                    ">=" => return i32::from(left >= right),
                    "==" => return i32::from(left == right),
                    "!=" => return i32::from(left != right),
                    "&&" => return left & right,
                    "||" => return left | right,
                    _ => unreachable!("{op}"),
                };
                let low = result.rem_euclid(8);
                if signed && low > 3 { low - 8 } else { low }
            }
            Self::If(parts) => {
                let branch = if parts[0].evaluate(names, signed) == 1 {
                    1
                } else {
                    2
                };
                parts[branch].evaluate(names, signed)
            }
            Self::Not(inner) => 1 - inner.evaluate(names, signed),
        }
    }
}

#[test]
fn proven_claims_are_true() {
    let (mut proven, mut missed, mut wrong) = (0_u32, 0_u32, 0_u32);
    for signed in [false, true] {
        let mut random = Random {
            state: 0x5eed,
            signed,
        };
        for _ in 0..600_u32 {
            let [given, claimed] = [random.condition(2), random.condition(2)];
            let mut source = String::from("const f := (a: T) => (b: T) => if ")
                .replace('T', if signed { "I3" } else { "U3" });
            given.write(&mut source);
            source.push_str(" then { claim ");
            claimed.write(&mut source);
            source.push_str("; } else ();");
            let numbers = if signed { -4_i32..4_i32 } else { 0_i32..8_i32 };
            let mut pairs = numbers
                .clone()
                .flat_map(|a| numbers.clone().map(move |b| [a, b]));
            let is_true = pairs.all(|names| {
                given.evaluate(names, signed) == 0_i32 || claimed.evaluate(names, signed) == 1_i32
            });
            let is_proven = problems(&source).is_empty();
            assert!(is_true || !is_proven, "{source}");
            match (is_true, is_proven) {
                (true, true) => proven += 1,
                (true, false) => missed += 1,
                _ => wrong += 1,
            }
        }
    }
    assert!(proven > 150 && wrong > 150, "{proven} {missed} {wrong}");
    assert!(missed * 4 < proven, "missed {missed}, proved {proven}");
}

const CONSTRAINTS: &str = "const is_nonzero: U8 -> Bool := n => n != 0;
    const NonZero := (n: U8) where is_nonzero(n);
    const Positive := (m: U8) where m > 0;
    const Below := (top: U8) => (n: U8) where n < top;
    const Digit := (n: Positive) where n < 10;
    type Range := (low: U8) × (high: U8) where low <= high;
    const at_least_one: U8 -> NonZero := n => if is_nonzero(n) then n else 1;";

#[track_caller]
fn assert_constraint_problems(source: &str, expected: &[&str]) {
    let found = problems(&format!("{CONSTRAINTS} {source}"));
    let found: Vec<_> = found.iter().map(|(message, _)| message.as_str()).collect();
    assert_eq!(found, expected, "{source}");
}

#[test]
fn conditions_of_types_are_proven_and_used() {
    for source in [
        "const a: NonZero := 5; const b: Digit := 9; const c: Range := Range::new((low := 1, high := 1));",
        "const f: U8 -> NonZero -> U8 := a => b => a / b; const g := f(1)(2);",
        "const f: U8 -> U8 := n => if n > 3 then 100 / at_least_one(n - 1) else 0;",
        "const f: Digit -> U4 := n => U4::from(100 / n % 10);",
        "const f: Below(8) -> U3 := n => U3::from(n);",
        "const f: Below(8) -> Below(9) := n => n;",
        "const f: (U8 -> NonZero) -> U8 := f => 100 / f(3);",
        "const f: U8 × NonZero -> U8 := p => p.0 / p.1;",
        // A function that calls itself is only followed for a while, but its type is enough.
        "const f: U8 -> NonZero := n => if n == 0 then 1 else f(n - 1); const g := (n: U8) => 100 / f(n);",
        "const f: Range -> Nat := r => Nat::from(r.high) - Nat::from(r.low);",
        "const f: Range -> Nat := Range::new((low := a, high := b)) => Nat::from(b) - Nat::from(a);",
        "const f: Range -> U8 := r => { let (low := a, high := b) := match { Range::new(p) => p }(r); a + b };",
        // The type under the condition decides what can be done with a value.
        "const f: NonZero -> U8 := n => n + 1; const g: NonZero -> NonZero -> Bool := a => b => a == b;",
        "const f: NonZero -> Option(U8) := n => U8::checked_from(n); const g: NonZero -> U24 := n => U24::from(n);",
        // Products are compared part by part.
        "const f: (p: U8 × U8) where p != (0, 0) -> U8 := _ => 1; const a := f((1, 0));",
        "const f: (p: U8 × U8) where p != (0, 0) -> U8 := p => if p.0 == 0 then 100 / p.1 else 100 / p.0;",
        "const f: U8 × U8 -> U8 × U8 -> U8 × U8 -> Unit := p => q => r => {
            claim p == p && p <= p && (p <= q || q <= p);
            if p <= q && q <= r then { claim p <= r; } else { };
            if p <= q && q <= p then { claim p == q; } else { };
        };",
        "const f: ((n: Nat) × U(n)) -> Unit := p => { claim p == p; };",
        // In a sum, the case is compared first.
        "const f: Option(U8) -> Option(U8) -> Unit := a => b => {
            claim a == a && a <= a && Option::none() <= a;
            if a == b then { claim b == a && !(a < b); } else { claim a < b || b < a; };
            if a == Option::none() then { claim a != Option::some(1); } else { };
        };",
        // This goes on forever, but each value is still equal to itself.
        "type List := (nil: Unit) ⨿ (cons: U8 × Box(List)); instance Eq(List); instance Ord(List);
        const f: List -> Unit := l => { claim l == l && l <= l; };",
        // So can the conditions of a part use earlier parts.
        "type Range2 := (low: U8) × (high: (high: U8) where high > low);
         const f: Range2 -> U8 := r => 100 / (r.high - r.low);
         const g: U8 -> Option(Range2) := x =>
             if x < 9 then Option::some(Range2::new((low := x, high := x + 1))) else Option::none();
         const h: IO(Range2) -> IO(U8) := read => @{ let r <- read; ret f(r); };
         const k: Range2 -> U8 := r => { let Range2::new((low := a, high := b)) := r; 9 / (b - a) };",
        "type Pair := (a: U1) × (b: (b: U1) where b <= a);
         const f: Pair -> U8 := match { Pair::new((a := 0, b := 0)) => 1, Pair::new((a := 1, b := _)) => 2 };",
        // Conditions can use earlier arguments, whether or not those are known when compiling.
        "const subtract: (a: U24) -> (b: U24) where b <= a -> U24 := a => b => a - b; const a := subtract(5)(3);
         const f: U24 -> U24 -> U24 := a => b => if b <= a then subtract(a)(b) else 0;
         const g: (x: U24) -> (y: U24) where y <= x -> U24 := subtract;",
        "const above: (n: U8) -> (m: U16) where m > U16::from(n) := n => U16::from(n) + 1;
         const f: U8 -> U16 := n => 100 / above(n); const g: U8 -> U16 := n => { let m := above(n); 100 / m };",
        "const f: (a: U8) -> (b: U8) where b <= a -> (c: U8) where c <= b := a => b => b;
         const g: (a: U8) -> (c: U8) where c <= a := a => f(a)(a / 2);",
        "const f: ((a: U8) -> (b: U8) where b > a) -> U8 -> U8 := f => x => 100 / f(x);",
        "const f: (p: (a: U8) × (b: U8)) where p.a < p.b -> (c: U8) where c == p.b := p => p.b;",
        "const f: U24 -> Option(NonZero) := n => NonZero::checked_from(n); const g: U8 := NonZero::from(5);",
        "const a: U(match { Option::none() => 3, Option::some(n) => 4 }(NonZero::checked_from(0))) := 7;",
        "const Wide := (n: Nat) where n > 4; const f: ∀(n: Wide). U(n) -> U(n) := x => x;
         const g: ∀(n: Wide). U(n) -> U(n) := x => f(x); const a: U5 := g(1);
         class C: $ -> $ := T => (c: T); instance ∀(n: Wide). C(U(n)) := (c := 0); const b: U5 := U5::c;",
        "const same: ∀T. T -> T := x => x; const f: NonZero -> NonZero := n => same(n);",
        "const f: NonZero -> U8 := (n: U8) => n;",
        // Types with the same values are equal.
        "const f: Option(NonZero) -> Option(Positive) := o => o;",
        "const a: Option(NonZero) := Option::some(5); const b: NonZero × U8 := (1, 0);",
        "const f: Option(NonZero) -> U8 := match { Option::none() => 0, Option::some(n) => 9 / n };",
        "const f: NonZero -> IO(NonZero) := n => @{ ret n; };",
        "const f := (n: U8) => { let m := at_least_one(n); 100 / m };",
        "const f: Option(U8) -> NonZero := o => match {
            Option::none() => 1,
            Option::some(n) => if n == 0 then 1 else n,
        }(o);",
    ] {
        assert_constraint_problems(source, &[]);
    }
}

#[test]
fn comparisons_follow_from_their_parts() {
    assert_constraint_problems(
        "const f: (o: Option(U8)) where o != Option::none() -> U8 := match { Option::some(x) => x };",
        &[],
    );
    for (source, problem) in [
        (
            "const f: U8 × U8 -> U8 × U8 -> Unit := p => q => { if p.0 == q.0 then { claim p == q; } else { }; };",
            "this claim can't be proven",
        ),
        (
            "const f: Option(U8) -> Option(U8) -> Unit := a => b => { if a <= b then { claim a < b; } else { }; };",
            "this claim can't be proven",
        ),
        // The laws of `T` are only used where something asks for them.
        (
            "const f: ∀T where T is Eq. Option(T) -> Unit := o => { claim o == o; };",
            "this claim can't be proven",
        ),
        (
            "type List: $ -> $ := T => (nil: Unit) ⨿ (cons: T × Box(List(T))); instance ∀T where T is Eq. Eq(List(T));
            const f: ∀T where T is Eq. List(T) -> Unit := l => { claim l == l; };",
            "this claim can't be proven",
        ),
        (
            "type M := U8; instance Eq(M) := ((==) := a => b => false, reflexive := x => { trust x == x; });",
            "this is false, so it can't be trusted",
        ),
        (
            "const f: ∀T where T is Eq. T -> U8 := x => { claim x == x; 1 };",
            "this claim can't be proven",
        ),
    ] {
        assert_constraint_problems(source, &[problem]);
    }
}

#[test]
fn values_must_meet_the_conditions_of_their_type() {
    let unmet = "this doesn't meet the condition of `NonZero`";
    let maybe = "this might not meet the condition of `NonZero`";
    for (source, expected) in [
        ("const a: NonZero := 0;", unmet),
        ("const a: NonZero := at_least_one(3) - 3;", unmet),
        ("const a: Option(NonZero) := Option::some(0);", unmet),
        ("const f: U8 -> NonZero := n => n;", maybe),
        // This can wrap around to zero.
        ("const f: NonZero -> NonZero := n => n + 1;", maybe),
        (
            "const f: NonZero -> NonZero -> NonZero := a => b => a * b;",
            maybe,
        ),
        ("const f: U8 -> NonZero := match { 0 => 1, n => n };", maybe),
        (
            "const f: U8 -> Range := n => Range::new((low := n, high := 9));",
            "this might not meet the condition of `(low: U8) × (high: U8) where low <= high`",
        ),
        (
            "const a: Digit := 10;",
            "this doesn't meet the condition of `Digit`",
        ),
        // Inside other types, nothing is converted by itself.
        (
            "const f: Option(NonZero) -> Option(U8) := o => o;",
            "expected `Option(U8)`, found `Option(NonZero)`",
        ),
        (
            "const f: Option(Digit) -> Option(NonZero) := o => o;",
            "expected `Option(NonZero)`, found `Option(Digit)`",
        ),
        (
            "const f: (NonZero -> U8) -> U8 -> U8 := f => f;",
            "expected `U8 -> U8`, found `NonZero -> U8`",
        ),
        (
            "const f: (a: U8) -> (b: U8) where b <= a -> U8 := a => b => a - b; const g := f(3)(5);",
            "this doesn't meet the condition of `(b: U8) where b <= a`",
        ),
        (
            "const f: (a: U8) -> (b: U8) where b <= a -> U8 := a => b => a - b; const g: U8 -> U8 -> U8 := a => b => f(b)(a);",
            "this might not meet the condition of `(b: U8) where b <= a`",
        ),
        (
            "const f: (p: U8 × U8) where p != (0, 0) -> U8 := _ => 1; const a := f((0, 0));",
            "this doesn't meet the condition of `(p: U8 × U8) where p != (0, 0)`",
        ),
        (
            "const p: (a: U8) × ((b: U8) where b <= a) := (a := 1, 2);",
            "this doesn't meet the condition of `(b: U8) where b <= a`",
        ),
        (
            "const f: U8 -> U8 -> (a: U8) × ((b: U8) where b <= a) := a => b => (a := a, b);",
            "this might not meet the condition of `(b: U8) where b <= a`",
        ),
        (
            "const f: ((a: U8) × ((b: U8) where b <= a)) -> ((a: U8) × ((b: U8) where b < a)) := p => p;",
            "expected `(a: U8) × ((b: U8) where b < a)`, found `(a: U8) × ((b: U8) where b <= a)`",
        ),
        (
            "const f: (a: U8) -> (b: U8) where b > a := a => a + 1;",
            "this might not meet the condition of `(b: U8) where b > a`",
        ),
        (
            "const f: (a: U8) -> (b: U8) where b <= a -> U8 := _ => b => b; const g: (a: U8) -> (b: U8) where b < a -> U8 := f;",
            "expected `(a: U8) -> (b: U8) where b < a -> U8`, found `(a: U8) -> (b: U8) where b <= a -> U8`",
        ),
        // Conversions give the type that they are named after.
        ("const f: U8 -> U8 := n => NonZero::from(n);", maybe),
        ("const a: U8 := NonZero::wrapping_from(256);", unmet),
        // So must what a name in `∀` stands for.
        (
            "const Wide := (n: Nat) where n > 4; const f: ∀(n: Wide). U(n) -> U(n) := x => x; const a: U3 := f(1);",
            "this doesn't meet the condition of `Wide`",
        ),
        (
            "const Wide := (n: Nat) where n > 4; class C: $ -> $ := T => (c: T); instance ∀(n: Wide). C(U(n)) := (c := 0); const a: U3 := U3::c;",
            "`U3` has no `c`",
        ),
        (
            "const F := (n: U8) where n / 0 == 1;",
            "this divides by zero",
        ),
        (
            "const f: Option(Range) -> U8 := match { Option::some(Range::new((low := 0, high := n))) => n, Option::none() => 0 };",
            "nothing covers `Option::some(Range::new(low := 1, high := _))`",
        ),
        ("const F := (n: U8) where n;", "expected `Bool`, found `U8`"),
    ] {
        assert_constraint_problems(source, &[expected]);
    }
}

#[test]
fn trusted_conditions_are_believed() {
    assert_proven(&[
        "(a: U8) => (b: U8) => { trust b != 0; a / b }",
        "(a: Int) => (b: Int) => { trust a * b == b * a + 1; claim a * b > b * a; }",
        "(f: U8 -> U8) => { trust f(0) > f(1); let n: (n: U8) where n > 0 := f(0); n }",
        "(a: Option(U8)) => @{ let n <- a; trust n > 5; claim n > 4; ret 100 / n; }",
        // Everything is true where the code can't be reached.
        "(n: U8) => if n < 3 && n > 5 then { trust n == 1; trust n != 1; n } else n",
    ]);
    assert_unproven(&[
        "(a: U8) => (b: U8) => { let c := { trust b != 0; a }; c / b }",
        "(a: U8) => (b: U8) => { trust b != 1; a / b }",
    ]);
    for (function, condition) in [
        ("(n: U8) => { trust n > 255; n }", "n > 255"),
        (
            "(n: U8) => if n > 3 then { trust n < 4; n } else n",
            "n < 4",
        ),
        ("(n: U8) => { trust n == 3; trust n == 4; n }", "n == 4"),
        ("(n: U8) => { trust false; n }", "false"),
    ] {
        let source = format!("const f := {function};");
        let message = "this is false, so it can't be trusted".to_owned();
        let at = source.find(condition).unwrap();
        assert_eq!(problems(&source), [(message, at)], "{source}");
    }
    // A default can be trusted in general, and still be wrong for a certain instance.
    let class = "class A: $ -> $ := T => (size: T -> U8)
        × (law: (x: T) -> Unit where T::size(x) > 3 := x => { trust T::size(x) > 3; });";
    let source = format!("{class} instance A(U8) := (size := x => x);");
    assert_eq!(problems(&source), []);
    let source = format!("{class} instance A(U8) := (size := _ => 3);");
    let problems = problems(&source);
    assert!(
        problems.len() == 1 && problems[0].0.contains("can't be trusted"),
        "{problems:?}"
    );
}

#[test]
fn trust_can_be_a_warning() {
    let source = "const f := (n: U8) => { trust n > 3; n };";
    let file = parse_file(source);
    let names = resolve(&file);
    assert_eq!(check(&file, &names).diagnostics(), []);
    let levels = syntax::LintLevels::default()
        .with(syntax::Lint::TrustedCondition, syntax::LintLevel::Warning);
    let checked = check_with_lints(&file, &names, levels);
    let [warning] = checked.diagnostics() else {
        panic!("{:?}", checked.diagnostics());
    };
    assert_eq!(warning.severity, syntax::Severity::Warning);
    assert_eq!(warning.span.byte_start, source.find("n > 3").unwrap());
}

const MATCHES: &str = "class Matches: $ -> $ := T =>
    (same: T -> T ~> Bool)
    × (differ: T -> T ~> Bool := a => b => !same(a)(b))
    × (reflexive: (x: T) -> Unit where T::same(x)(x) := _ => ())
    × (symmetric: (a: T) -> (b: T) where T::same(a)(b) -> Unit where T::same(b)(a) := _ => _ => ());
";

#[test]
fn instances_can_leave_out_parts_with_a_default() {
    for (source, problem) in [
        ("instance Matches(U8) := (same := a => b => a == b);", None),
        (
            "instance Matches(U8) := (same := a => b => a == b, reflexive := _ => ());",
            None,
        ),
        // Operations can be used wherever they come from.
        (
            "instance Matches(U8) := (same := a => b => a == b);
            const a: Unit := { claim U8::differ(1)(2); claim !U8::differ(1)(1); Matches(U8)::reflexive(1); };",
            None,
        ),
        (
            "instance Matches(U8) := (same := a => b => a == b, differ := _ => _ => true);
            const a: Unit := { claim U8::differ(1)(1); };",
            None,
        ),
        // A default is only proven for the types that use it.
        (
            "instance Matches(U8) := (same := _ => _ => false);",
            Some(
                "this instance needs its own `reflexive`, since the default has a problem: \
                 this doesn't meet the condition of `Unit where T::same(x)(x)`",
            ),
        ),
        (
            "instance Matches(U8) := (same := a => b => a <= b);",
            Some(
                "this instance needs its own `symmetric`, since the default has a problem: \
                 this might not meet the condition of `Unit where T::same(b)(a)`",
            ),
        ),
        (
            "instance Matches(U8) := ();",
            Some("this instance needs a `same`"),
        ),
        // The sum inside decides which cases there are.
        (
            "type Coin := (heads: Unit) ⨿ (tails: Unit);
            instance Eq(Coin);
            instance Matches(Coin) := (same := a => b => a == b);",
            None,
        ),
        (
            "instance ∀A where A is Eq. Matches(A × U8) := (same := a => b => a.1 == b.1);",
            None,
        ),
        (
            "instance ∀A where A is Matches. Matches(A × U8) := (same := a => b => A::same(a.0)(b.0));",
            Some(
                "this instance needs its own `reflexive`, since the default has a problem: \
                 this might not meet the condition of `Unit where T::same(x)(x)`",
            ),
        ),
    ] {
        let found = problems(&format!("{MATCHES}{source}"));
        let found: Vec<_> = found.iter().map(|(message, _)| message.as_str()).collect();
        assert_eq!(found.first().copied(), problem, "{source}: {found:?}");
    }
}

#[test]
fn defaults_are_checked_in_their_class() {
    for (source, problem) in [
        ("class A: $ -> $ := T => (a: T) × (b: T := a);", None),
        (
            "class A: $ -> $ := T => (a: T) × (b: U8 := a);",
            Some("expected `U8`, found `T`"),
        ),
        (
            "class A: $ -> $ := T => (a: U8 := 256);",
            Some("this number doesn't fit in `U8`"),
        ),
        // Later parts aren't known yet, but the class is.
        (
            "class A: $ -> $ := T => (a: T := T::b) × (b: T);
            instance A(U8) := (b := 3);
            const c: Unit := { claim U8::a == 3; claim U8::b == 3; };",
            None,
        ),
        // Types can use the operations that a default gives.
        (
            "class A: $ -> $ := T => (size: Nat := 2) × (number: U(size));
            instance A(U8) := (number := 3);
            instance A(U3) := (number := 4);",
            Some("this number doesn't fit in `U2`"),
        ),
        // Only what an instance uses has to be proven.
        (
            "class A: $ -> $ := T => (a: U8) × (b: U8 := 100 / a);
            instance A(U3) := (a := 5);
            instance A(U4) := (a := 0, b := 1);",
            None,
        ),
        (
            "class A: $ -> $ := T => (a: U8) × (b: U8 := 100 / a);
            instance A(U3) := (a := 0);",
            Some(
                "this instance needs its own `b`, since the default has a problem: \
                 this divides by zero",
            ),
        ),
        (
            "class A: $ -> $ := T => (a: T := T::a); instance A(U8) := ();",
            None,
        ),
    ] {
        let found = problems(source);
        let found: Vec<_> = found.iter().map(|(message, _)| message.as_str()).collect();
        assert_eq!(found.first().copied(), problem, "{source}: {found:?}");
    }
}

#[test]
fn proofs_in_defaults_end() {
    for (source, problem) in [
        // Each of these only repeats the other.
        (
            "class A: $ -> $ := T => (a: (x: U8) -> Unit where x == 3) × (b: (x: U8) -> Unit where x == 3 := a);
            instance A(U8) := (a := x => U8::b(x));",
            Some(
                "this instance needs its own `b`, since the default has a problem: \
                 `a` might never end, so only code that runs can use it",
            ),
        ),
        (
            "class A: $ -> $ := T => (a: (x: U8) -> Unit where x == 3 := x => T::b(x))
                × (b: (x: U8) -> Unit where x == 3 := x => T::a(x));
            instance A(U8) := ();",
            Some(
                "this instance needs its own `a`, since the default has a problem: \
                 `b` might never end, so only code that runs can use it",
            ),
        ),
        (
            "class A: $ -> $ := T => (a: (x: U8) -> Unit where x == 3 := x => T::a(x));
            instance A(U8) := ();",
            Some(
                "this instance needs its own `a`, since the default has a problem: \
                 this might never end, since nothing shows that an argument gets smaller",
            ),
        ),
        // An instance doesn't have to be a tuple.
        (
            "class A: $ -> $ := T => (a: (x: U8) -> Unit where x == 3);
            const parts: (a: (x: U8) -> Unit where x == 3) := (a := x => U8::a(x));
            instance A(U8) := parts;",
            Some("`a` might never end, so only code that runs can use it"),
        ),
        // What the instance defines matters too.
        (
            "class A: $ -> $ := T => (make: U8 -> Unit where false) × (a: Unit where false := make(1));
            const spin: U8 -> Unit where false := x => spin(x);
            instance A(U8) := (make := spin);",
            Some("this might never end, since nothing shows that an argument gets smaller"),
        ),
        (
            "type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
            class Size: $ -> $ := T => (zero: T -> Bool) × (all: (x: T) -> Unit where T::zero(x) := _ => ());
            instance Size(U8) := (zero := x => x >= 0);
            instance ∀A where A is Size. Size(List(A)) := (
                zero := match { List::empty() => true, List::more(a, Box::new(rest)) => A::zero(a) && List(A)::zero(rest) },
                all := match {
                    List::empty() => (),
                    List::more(a, Box::new(rest)) => { A::all(a); List(A)::all(rest); },
                },
            );",
            None,
        ),
    ] {
        let found = problems(source);
        let found: Vec<_> = found.iter().map(|(message, _)| message.as_str()).collect();
        assert_eq!(found.first().copied(), problem, "{source}: {found:?}");
    }
}

/// Instances that prove the laws of `Eq` and `Ord` by themselves, and functions that use them.
const LAWS: &str = r"
    type Tree := (leaf: U8) ⨿ (node: Box(Tree) × Box(Tree));
    instance Eq(Tree) := (
        (==) := a => b => match {
            (Tree::leaf(x), Tree::leaf(y)) => x == y,
            (Tree::node(Box::new(x), Box::new(y)), Tree::node(Box::new(z), Box::new(w))) => x == z && y == w,
            _ => false,
        }(a, b),
        reflexive := match {
            Tree::leaf(_) => (),
            Tree::node(Box::new(a), Box::new(b)) => {
                Tree::reflexive(a);
                Tree::reflexive(b);
            },
        },
        symmetric := match {
            Tree::leaf(a) => match { Tree::leaf(b) => () },
            Tree::node(Box::new(a), Box::new(b)) => match {
                Tree::node(Box::new(c), Box::new(d)) => {
                    Tree::symmetric(a)(c);
                    Tree::symmetric(b)(d);
                },
            },
        },
        transitive := match {
            Tree::leaf(_) => match { Tree::leaf(_) => match { Tree::leaf(_) => () } },
            Tree::node(Box::new(a), Box::new(b)) => match {
                Tree::node(Box::new(c), Box::new(d)) => match {
                    Tree::node(Box::new(e), Box::new(f)) => {
                        Tree::transitive(a)(c)(e);
                        Tree::transitive(b)(d)(f);
                    },
                },
            },
        },
    );
    type Holder: $ -> $ := T => (value: T);
    instance ∀T where T is Eq. Eq(Holder(T)) := (
        (==) := a => b => a.value == b.value,
        reflexive := x => T::reflexive(x.value),
        symmetric := x => y => T::symmetric(x.value)(y.value),
        transitive := x => y => z => Eq(T)::transitive(x.value)(y.value)(z.value),
    );
    type Down: $ -> $ := T => (value: T);
    instance ∀T where T is Eq. Eq(Down(T));
    instance ∀T where T is Ord. Ord(Down(T)) := (
        (<=) := x => y => y.value <= x.value,
        total := x => y => T::total(y.value)(x.value),
        transitive := x => y => z => Ord(T)::transitive(z.value)(y.value)(x.value),
        antisymmetric := x => y => {
            T::antisymmetric(x.value)(y.value);
        },
    );
    const sorted: ∀T where T is Ord. (a: T) -> (b: T) where a <= b -> (c: T) where b <= c -> T := a => b => c => {
        Ord(T)::transitive(&a)(&b)(&c);
        let d: (d: T) where a <= d := c;
        d
    };
    const pairs: (p: U8 × Option(U3)) -> Unit := p => {
        (U8 × Option(U3))::reflexive(&p);
        claim p == p;
    };
    const any: ∀T where T is Eq. Option(T) -> Unit := o => {
        Option(T)::reflexive(&o);
        claim o == o;
    };
";

#[test]
fn the_laws_of_comparisons_can_be_proven() {
    assert_eq!(problems(LAWS), []);
    for source in [
        "type Mod := Int; instance Eq(Mod) := ((==) := Mod::new(a) => Mod::new(b) => Int::clone(a) % 7 == Int::clone(b) % 7);",
        "type Down := U8; instance Eq(Down);
        instance Ord(Down) := ((<=) := Down::new(a) => Down::new(b) => b <= a);",
        // Anything that only the compiler compares follows the laws.
        "const f: (a: U8 × Option(I4)) -> (b: U8 × Option(I4)) where a == b -> Unit where b == a :=
            a => b => (U8 × Option(I4))::symmetric(&a)(&b);",
        "const f: ∀T where T is Ord. (a: T) -> (b: T) where a < b -> Unit where a <= b := a => b => { T::total(&a)(&b); };",
        "const f: ∀(n: Nat). (a: U(n)) -> Unit where a == a := a => U(n)::reflexive(&a);",
    ] {
        assert_eq!(problems(source), [], "{source}");
    }
}

#[test]
fn comparisons_must_follow_their_laws() {
    let own = |name: &str| format!("this instance needs its own `{name}`");
    for (source, expected) in [
        (
            "type M := U8; instance Eq(M) := ((==) := M::new(a) => M::new(b) => a < b);",
            &["reflexive", "symmetric"][..],
        ),
        (
            "type M := U8; instance Eq(M) := ((==) := M::new(a) => M::new(b) => a <= *b + 1 && b <= *a + 1);",
            &["reflexive", "transitive"],
        ),
        (
            "type M := U8; instance Eq(M); instance Ord(M) := ((<=) := _ => _ => true);",
            &["antisymmetric"],
        ),
        (
            "type M := U8; instance Eq(M); instance Ord(M) := ((<=) := M::new(a) => M::new(b) => a < b);",
            &["total", "antisymmetric"],
        ),
        (
            "type M: $ -> $ := T => (value: T); instance ∀T where T is Eq. Eq(M(T)) := ((==) := a => b => a.value == b.value);",
            &["reflexive", "symmetric", "transitive"],
        ),
    ] {
        let found = problems(source);
        assert_eq!(found.len(), expected.len(), "{source}: {found:?}");
        for ((message, _), name) in found.iter().zip(expected) {
            assert!(message.starts_with(&own(name)), "{source}: {found:?}");
        }
    }
    // The laws of an order are about `==` too.
    let source = "type M := U8; instance Ord(M); instance Eq(M) := ((==) := _ => _ => true);";
    let found = problems(source);
    assert!(
        found.len() == 1
            && found[0]
                .0
                .starts_with("`Ord` has laws that can be about `Eq`"),
        "{found:?}"
    );
    let source = "const f: ∀T where T is Ord. T -> Unit := x => { T::transitive(x)(x)(x); };";
    assert_eq!(
        problems(source)[0].0,
        "`Eq` and `Ord` both have this, so the class must be named"
    );
}

/// A function that never ends for most numbers, and would make anything true if it did.
const ODD: &str = "const odd: U8 -> Bool := n => if n == 0 then true else !odd(n);";

#[test]
fn only_code_that_runs_can_use_functions_that_might_not_end() {
    let pair = "(f: U8 -> Bool) × (x: (y: U8) where f(y) == f(y))";
    let class = "class Odd: $ -> $ := T => (odd: T -> Bool)";
    let instance = "type M := U8; instance Eq(M);
        instance Odd(M) := (odd := n => if n == M::new(0) then true else !M::odd(n)";
    for (source, name) in [
        (
            "const f: (n: U8) where n != 0 -> U8 -> U8 := n => m => { claim odd(n) == !odd(n); 100 / m };".to_owned(),
            "odd",
        ),
        (
            "const f: U8 -> U8 := n => { trust odd(n) == odd(n); n };".to_owned(),
            "odd",
        ),
        // Another name for it changes nothing.
        (
            "const f: (n: U8) where n != 0 -> U8 -> U8 := n => m => { let a := odd; let c := a; claim c(n) == !c(n); 100 / m };".to_owned(),
            "c",
        ),
        (
            "const f: U8 -> U8 := n => { let p := (run := odd, size := 3); claim p.run(n) == p.run(n); n };".to_owned(),
            "p",
        ),
        (
            "const f: U8 -> U8 := n => { let g: U8 -> Bool := x => odd(x); claim g(n) == g(n); n };".to_owned(),
            "g",
        ),
        // Conditions and types.
        (
            "const f: (n: U8) -> (r: U8) where odd(n) == odd(n) := n => n;".to_owned(),
            "odd",
        ),
        (
            "const Same: Bool -> $ := x => (y: U8) where x == x;
            const f: U8 -> U8 := n => { let y: Same(odd(n)) := 1; y };".to_owned(),
            "odd",
        ),
        (
            "const g: U8 -> Nat := n => if n == 3 then 9 else g(n + 1); const a: U(g(1)) := 4;".to_owned(),
            "g",
        ),
        // Conditions use these arguments and parts.
        (
            "const g: (f: U8 -> Bool) -> (n: U8) -> (r: U8) where f(n) == f(n) := _ => n => n;
            const f: U8 -> U8 := n => g(odd)(n);".to_owned(),
            "odd",
        ),
        (
            format!("type Pair := {pair}; const f: U8 -> Pair := n => Pair::new((f := odd, x := n));"),
            "odd",
        ),
        (
            format!("const f: U8 -> {pair} := n => {{ let c := odd; (f := c, x := n) }};"),
            "c",
        ),
        // So do these operations.
        (
            format!("{class}; {instance});
                const g: ∀T where T is Odd. (x: T) -> (r: U8) where T::odd(x) == T::odd(x) := _ => 1;
                const f: M -> U8 := n => g(n);"),
            "odd",
        ),
        (
            format!("{class} × (law: (x: T) -> Unit where T::odd(x) == T::odd(x)); {instance}, law := _ => ());"),
            "odd",
        ),
        (
            "type M := U8; instance Eq(M);
            instance Ord(M) := ((<=) := M::new(a) => M::new(b) => if odd(*a) then a <= b else a <= b);".to_owned(),
            "(<=)",
        ),
    ] {
        let source = format!("{ODD} {source}");
        let message = format!("`{name}` might never end, so only code that runs can use it");
        let found = problems(&source);
        let found: Vec<_> = found.iter().map(|(message, _)| message).collect();
        assert_eq!(found, [&message], "{source}");
    }
    let source = format!(
        "{ODD} {class} × (two: T -> U8 := x => {{ claim T::odd(x) == T::odd(x); 1 }}); {instance});"
    );
    assert_eq!(
        problems(&source)[0].0,
        "this instance needs its own `two`, since the default has a problem: \
         `odd` might never end, so only code that runs can use it"
    );
}

#[test]
fn code_that_runs_can_go_on_forever() {
    for source in [
        // The result of something that ended can be relied on.
        "const f: U8 -> U8 := n => if odd(n) then { let x := odd(n); claim x == x; 1 } else 2;",
        "const g: (x: Bool) -> (r: Bool) where r == x := x => x; const f: U8 -> Bool := n => g(odd(n));",
        "const f: (U8 -> Bool) -> U8 ~> U8 := g => n => { let h := g; claim h(n) == g(n); 1 };",
        "const sum: Nat -> Int := n => if n == 0 then 0 else sum(Nat::from(Int::clone(&n) - 1)) + n;
        const f: Unit := { claim sum(3) == 6; };",
        "const Row: $ -> Nat -> $ := T => n => if n == 0 then Unit else T × Row(T)(Nat::from(n - 1));
        const a: Row(U8)(2) := (1, (2, ()));",
        "type Loop := (run: Loop -> U8); const f: Loop -> U8 := l => l.run(l);",
        // A default is code, and not part of the type around it.
        "class Run: $ -> $ := T => (run: T -> Bool) × (again: T -> Bool := x => T::run(x));
        instance Run(U8) := (run := odd); const f: U8 -> Bool := n => U8::again(n);",
    ] {
        let source = format!("{ODD} {source}");
        assert_eq!(problems(&source), [], "{source}");
    }
}

/// Functions and instances for some numbers only.
const LIMITED: &str = "
    const f: ∀(n: Nat) where n != 0. U(n) -> U(n) := x => x;
    const ok: U8 := f(3);
    const size: ∀(n: Nat) where n > 2. U(n) -> Nat := _ => 100 / n;
    const pass: ∀(n: Nat) where n > 5. U(n) -> Nat := x => size(x);
    const less: ∀(n: Nat). ∀(m: Nat) where m < n. U(n) -> U(m) -> Nat := _ => _ => 10 / (n - m);
    const use_less: Nat := less(U8::from(3))(U4::from(3));
    type Bits: Nat -> $ := n => U(n);
    instance ∀(n: Nat) where n > 2. Eq(Bits(n));
    const eq: Bits(3) -> Bool := b => b == b;
    class Sized: (n: Nat) where n > 1 -> $ -> $ := n => T => (get: T -> U(n));
    instance Sized(4)(U8) := (get := x => U4::wrapping_from(x));
    const two: ∀(n: Nat) where n > 2 where n < 9. U(n) -> U(n) := x => x;
    const t: U4 := two(1);
    const gen: ∀(n: Nat) where n > 2 && n < 9. U(n) -> U(n) := x => two(x);
    const many: ∀(n: Nat) where n > 0. ∀(T: $) where T is Eq && n < 9. T -> U(n) -> Bool := x => _ => x == x;
    const few: ∀(n: Nat). ∀(T: $) where T is Eq && 0 < n && n < 9. T -> U(n) -> Bool := many;
    const here: ∀(n: Nat). U(n) -> Nat := x => if n > 2 then size(x) else 0;";

#[test]
fn conditions_after_forall_can_be_about_values() {
    assert_eq!(problems(LIMITED), []);
    let direct = |ty: &str| format!("this doesn't meet the condition of `{ty}`");
    let unsure = |ty: &str| format!("this might not meet the condition of `{ty}`");
    for (source, message) in [
        ("const a: U0 := f(0);", direct("(n: Nat) where n != 0")),
        (
            "const a: ∀(n: Nat) where n > 1. U(n) -> Nat := x => size(x);",
            unsure("(n: Nat) where n > 2"),
        ),
        (
            "const a: Nat := less(U8::from(3))(U8::from(3));",
            direct("(m: Nat) where m < n"),
        ),
        (
            "const a: Bool := many(())(U9::from(1));",
            direct("(T: $) where n < 9"),
        ),
        (
            "const a: Bits(2) -> Bool := b => b == b;",
            "`Bits(2)` has no instance of `Eq`".to_owned(),
        ),
        (
            "instance Sized(1)(U8) := (get := x => U1::wrapping_from(x));",
            direct("(n: Nat) where n > 1"),
        ),
        // A function for some numbers isn't one for all of them.
        (
            "const a: (∀(n: Nat). U(n) -> Nat) -> Nat := h => h(U2::from(1)); const b: Nat := a(size);",
            unsure("(n: Nat) where n > 2"),
        ),
        (
            "const a: ∀(n: Nat) where n. U(n) -> U8 := _ => 1;",
            "expected `Bool`, found `Int`".to_owned(),
        ),
        (
            "const a: ∀n where n != 0. U(n) -> U8 := _ => 1;",
            "nothing decides the type of this, so it must be stated".to_owned(),
        ),
    ] {
        let source = format!("{LIMITED} {source}");
        let found = problems(&source);
        let found: Vec<_> = found.iter().map(|(message, _)| message).collect();
        assert_eq!(found, [&message], "{source}");
    }
}

#[test]
fn operations_can_be_functions_if_they_always_work() {
    let known = "const NonZero := (d: U8) where d != 0;
        const fold: (U8 -> NonZero -> U8) -> U8 := f => f(1)(2);";
    for (ty, value) in [
        ("U8 -> NonZero -> U8", "(/)"),
        ("U8 -> (d: U8) where d > 3 -> U8", "(%)"),
        ("NonZero -> NonZero -> U8", "(+)"),
        ("NonZero -> U8", "(/)(100)"),
        ("U8 -> NonZero -> U8", "n => (/)(n)"),
        ("U8 -> U8", "n => (/)(n)(2)"),
        ("U8", "fold((/))"),
        // The first argument can say something about the second one.
        ("(a: U8) -> (b: U8) where b > a -> U8", "(/)"),
        ("(a: U8) where a > 2 -> (b: U8) where b >= a -> U8", "(/)"),
        ("(n: U24) where n < 200 -> U8", "U8::from"),
        ("(n: U8) where n > 3 -> NonZero", "NonZero::from"),
        ("U8 -> U24", "U24::from"),
        (
            "U24 -> U8",
            "n => if n < 9 then { let c: U24 -> U8 := _ => U8::from(n); c(n) } else 0",
        ),
    ] {
        let source = format!("{known} const a: {ty} := {value};");
        assert_eq!(problems(&source), [], "{source}");
    }
    let zero = "this could divide by zero";
    for (ty, value, message) in [
        // The argument that is there needs its own proof.
        (
            "U24 -> NonZero -> U8",
            "n => (/)(U8::from(n))",
            "this number might not fit in `U8`",
        ),
        ("U8 -> U8 -> U8", "(/)", zero),
        ("U8 -> U8", "(%)(1)", zero),
        ("U8 -> (d: U8) where d < 3 -> U8", "(/)", zero),
        ("(a: U8) -> (b: U8) where b >= a -> U8", "(/)", zero),
        ("U8 -> U8", "x => { let f := (/); f(x)(2) }", zero),
        ("U8", "(/)(1)(0)", "this divides by zero"),
        (
            "(n: U24) where n < 300 -> U8",
            "U8::from",
            "this number might not fit in `U8`",
        ),
        (
            "U8 -> NonZero",
            "NonZero::from",
            "this might not meet the condition of `NonZero`",
        ),
        (
            "U8 -> NonZero -> U16",
            "(/)",
            "expected `U8 -> U8 -> U16`, found `U8 -> U8 -> U8`",
        ),
    ] {
        let source = format!("{known} const a: {ty} := {value};");
        let found = problems(&source);
        assert!(
            found.len() == 1 && found[0].0 == message,
            "{source}: {found:?}"
        );
    }
}

/// Classes with `/` or `%`, where the divisor can have a condition or not.
const DIVISION: &str = "
    const halve: ∀T where T is Div. T -> (b: T) where b != T::zero ~> T := a => b => a / b;
    const safe: ∀T where T is Div. T -> T ~> Option(T) := a => b =>
        if b == T::zero then Option::none() else Option::some(a % b);
    const fn: ∀T where T is Div. T -> (b: T) where b != T::zero ~> T := (/);
    const one: U8 := halve(8)(2);
    const size: U(halve(8)(2)) := 7;
    type Meters := U8;
    instance Add(Meters); instance Sub(Meters); instance Mul(Meters); instance Num(Meters); instance Eq(Meters);
    instance Div(Meters);
    const m: Meters -> Meters := a => a / Meters::new(2);
    class Over: $ -> $ := T => ((/): T -> T ~> T);
    type Path := U8;
    instance Over(Path) := ((/) := a => b => a);
    const join: Path -> Path ~> Path := a => b => a / b;
    class Cut: $ -> $ := T => (size: T -> Nat) × ((%): (a: T) -> (b: T) where T::size(b) < T::size(a) ~> T);
    const cut: ∀T where T is Cut. (a: T) -> (b: T) where T::size(b) < T::size(a) ~> T := a => b => a % b;";

#[test]
fn classes_say_which_divisors_work() {
    assert_eq!(problems(DIVISION), []);
    let condition = |ty: &str| format!("(b: {ty}) where b != T::zero");
    let unsure = |ty: &str| format!("this might not meet the condition of `{ty}`");
    for (source, message) in [
        (
            "const a: ∀T where T is Div. T -> T -> T := a => b => a / b;",
            unsure(&condition("T")),
        ),
        (
            "const a: ∀T where T is Div. T -> T -> T := (%);",
            unsure(&condition("T")),
        ),
        (
            "const a: Meters -> Meters -> Meters := a => b => a / b;",
            unsure(&condition("Meters")),
        ),
        (
            "const a: Meters -> Meters := a => a / Meters::zero;",
            format!("this doesn't meet the condition of `{}`", condition("Meters")),
        ),
        // The condition can be about both sides.
        (
            "const a: ∀T where T is Cut. T -> T -> T := a => b => a % b;",
            unsure("(b: T) where T::size(b) < T::size(a)"),
        ),
        (
            "const a: ∀T where T is Num. T -> T -> T := a => b => a / b;",
            "`T` has no instance of `Div`".to_owned(),
        ),
        // An instance can't work for fewer divisors than its class says.
        (
            "type M := U8; instance Add(M); instance Sub(M); instance Mul(M); instance Num(M); instance Eq(M);
            instance Div(M) := ((/) := M::new(a) => M::new(b) => M::new(a / (b - 1)), (%) := a => _ => a);",
            "this could divide by zero".to_owned(),
        ),
        (
            "class Wrong: $ -> $ := T => ((/): T -> U8 -> T);",
            "expected `T -> T ~> T`, found `T -> U8 -> T`".to_owned(),
        ),
    ] {
        let source = format!("{DIVISION} {source}");
        let found = problems(&source);
        let found: Vec<_> = found.iter().map(|(message, _)| message).collect();
        assert_eq!(found, [&message], "{source}");
    }
}
