use crate::tests::assert_problems;

const GIVEN: &str = "const missing: ∀T. T := missing;
    const show: &Int -> IO(Unit) := missing; const look: &Int -> Bool := missing;
    const both: &Int -> Int -> Bool := missing; const eat: Int -> Unit := missing;
    const with: (&Int -> &Int) -> Int -> Bool := missing;
    type View: Lifetime -> $ -> $ := a => T => (of: Ref(a)(T)) × (n: U8);";

#[test]
fn borrowed_values_can_be_used_while_the_values_are_there() {
    for source in [
        "const f: &Int -> &Int := x => x;",
        "const f: &Int -> &Int := x => { let y := x; y };",
        "const f: ∀(a: Lifetime). Ref(a)(Int) -> &Int -> Ref(a)(Int) := x => y => if look(y) then x else x;",
        "const f: ∀(a: Lifetime). View(a)(Int) -> &Int := v => v.of;",
        "const id: ∀T. T -> T := x => x; const f: &Int -> &Int := x => id(x); const g: &Int -> &Int := x => id(id)(x);",
        "const f: Int -> IO(Unit) := n => @{ show(&n); show(&n); };",
        "const f: Int -> IO(Unit) := n => @{ show(&n); let m := n; show(&m) };",
        "const f: &Int -> IO(Unit) := n => show(n);",
        "const f: &Int -> U8 -> Bool := n => _ => look(n);",
        "const f: Int -> Int -> Bool := x => y => { let a := &x; let b := &y; let pair := (a, b); let _ := eat(y); look(a) };",
        "const f: Int -> Int -> Bool := x => y => { let a := &x; let b := &y; let pair := (a, b); let _ := eat(y); look(pair.0) };",
        "const f: (Int × Int) -> Bool := p => { let a := &p.0; let _ := eat(p.1); look(a) };",
        "const h: (&Int -> &Int) -> Int -> Bool := g => z => look(g(&z)); const t: Bool := h(x => x)(3);",
        "const f: Int -> Bool := z => { let g := y => y; look(g(&z)) };",
        "const primes: Int := 3; const f: U8 -> Bool := _ => look(&primes);",
        "const f: Int -> Bool := n => { let keep := _ => look(&n); keep(1) && keep(2) };",
        "const Both: $ := &U8 -> &U8;",
        "const f: ∀(a: Lifetime). Ref(a)(Int) -> View(a)(Int) := x => View::new((of := x, n := 1));",
        "const f: Int -> Bool := x => { let v := View::new((of := &x, n := 1)); look(v.of) };",
        "const f: Option(&Int) -> &Int -> Bool := o => d => match { Option::some(x) => look(x), Option::none() => look(d) }(o);",
        "const f: ∀(a: Lifetime). Option(Ref(a)(Int)) -> Ref(a)(Int) -> Ref(a)(Int) := o => d => match { Option::some(x) => x, Option::none() => d }(o);",
        "const f: Int -> IO(Bool) := n => @{ show(&n); let m <- IO::pure(5); show(&m); ret look(&n); };",
        "type Fn := (run: U8 -> Bool); const f: &Int -> Fn := n => Fn::new((run := _ => look(n)));",
        "const compose: ∀A. ∀B. ∀C. (A -> B) ~> (B -> C) ~> A ~> C := f => g => x => g(f(x)); const i: &Int -> &Int := x => x; const j: Int -> Bool := x => look(compose(i)(i)(&x));",
        "const f: Option(Int) -> Int ~> Option(Unit) := o => n => @{ let m <- o; let ok := look(&m); ret eat(n); };",
        "const f: Int -> Bool := n => { let p: &Int := &n; let same: &Int -> &Int := y => y; look(same(p)) };",
        "const f: &(&Int × &Int) -> Bool := p => look(*p.0) && look(*p.1);",
        "const primes: Int := 3; const f: ∀(a: Lifetime). U8 -> Ref(a)(Int) := _ => &primes;",
        "const f: (x: &Int) -> (y: U8) -> &Int := x => _ => x;
         const g: Int -> Bool := n => { let r := f(&n)(3); look(r) };",
        "type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
         const first: ∀T. &List(T) -> Option(&T) := match {
             List::empty() => Option::none(), List::more(x, _) => Option::some(x) };",
    ] {
        assert_problems(&format!("{GIVEN} {source}"), &[]);
    }
}

#[test]
fn borrowed_values_cannot_outlive_the_values() {
    for (source, problem, place) in [
        (
            "const f: Int -> Bool := x => { let r := &x; let _ := eat(x); look(r) };",
            "this borrows `x`, which was already given away",
            "r",
        ),
        (
            "const f: Int -> Bool := x => { let v := View::new((of := &x, n := 1)); let _ := eat(x); look(v.of) };",
            "this borrows `x`, which was already given away",
            "v.of",
        ),
        (
            "const f: Int -> Bool := x => both(&x)(x);",
            "this borrows `x`, which was already given away",
            "both(&x)",
        ),
        (
            "const f: Int -> Bool := x => { let p := (&x, x); true };",
            "this borrows `x`, which was already given away",
            "&x",
        ),
        (
            "const f: Int -> IO(Unit) := n => { let act := show(&n); let _ := eat(n); act };",
            "this borrows `n`, which was already given away",
            "act",
        ),
        (
            "const f: Int -> IO(Unit) := n => @{ let act := show(&n); let m := n; act };",
            "this borrows `n`, which was already given away",
            "act",
        ),
        (
            "const f: Int -> Bool := x => { let g := both(&x); let _ := eat(x); g(3) };",
            "this borrows `x`, which was already given away",
            "g",
        ),
        (
            "const f: Int -> Bool := x => { let g := y => y; let r := g(&x); let _ := eat(x); look(r) };",
            "this borrows `x`, which was already given away",
            "r",
        ),
        (
            "const f: Int -> Option(Bool) := n => @{ let r <- Option::some(&n); let m := n; ret true; };",
            "this borrows `n`, which was already given away",
            "Option::some(&n)",
        ),
        (
            "const f: (x: &Int) -> (y: U8) -> &Int := x => _ => x;
             const g: Int -> Bool := n => { let r := f(&n)(3); let _ := eat(n); look(r) };",
            "this borrows `n`, which was already given away",
            "r",
        ),
        (
            "const f: Int -> IO(Unit) := n => show(&n) >>= (_ => { let _ := eat(n); IO::pure(()) });",
            "this borrows `n`, which was already given away",
            "show(&n)",
        ),
        (
            "const f: &Int -> &Int := x => { let y := 3; &y };",
            "this borrows `y`, which doesn't last long enough",
            "&y",
        ),
        (
            "const f: Int -> IO(Unit) := n => show(&n);",
            "this borrows `n`, which doesn't last long enough",
            "show(&n)",
        ),
        (
            "const f: Int -> Int -> Bool := x => both(&x);",
            "this borrows `x`, which doesn't last long enough",
            "both(&x)",
        ),
        (
            "const f: Int -> Bool := x => { let r := { let y := 3; &y }; look(r) };",
            "this borrows `y`, which doesn't last long enough",
            "&y",
        ),
        (
            "const f: Int -> Bool := w => with(_ => &w)(3);",
            "this borrows `w`, which doesn't last long enough",
            "&w",
        ),
        (
            "type Fn := (run: U8 -> Bool); const f: Int -> Fn := n => { let r := &n; Fn::new((run := _ => look(r))) };",
            "this borrows `n`, which doesn't last long enough",
            "{ let r := &n; Fn::new((run := _ => look(r))) }",
        ),
        (
            "const f: &Int -> &Int := _ => &3;",
            "this borrows a value that doesn't last long enough",
            "&3",
        ),
    ] {
        assert_problems(&format!("{GIVEN} {source}"), &[(problem, place)]);
    }
}

#[test]
fn functions_keep_to_the_lifetimes_in_their_type() {
    for (source, place) in [
        (
            "const f: ∀(a: Lifetime). Ref(a)(Int) -> &Int -> Ref(a)(Int) := x => y => y;",
            "y",
        ),
        (
            "const f: ∀(a: Lifetime). &Int -> Ref(a)(Int) := x => x;",
            "x",
        ),
        (
            "const f: ∀(a: Lifetime). ∀(b: Lifetime). Ref(a)(Int) -> Ref(b)(Int) -> Ref(b)(Int) := x => y => if look(y) then x else y;",
            "x",
        ),
        (
            "const f: ∀(a: Lifetime). Ref(a)(Int) -> &Int -> View(a)(Int) := x => y => View::new((of := y, n := 1));",
            "View::new((of := y, n := 1))",
        ),
        (
            "const id: ∀T. T -> T := x => x; const f: ∀(a: Lifetime). Ref(a)(Int) -> &Int -> Ref(a)(Int) := x => y => id(y);",
            "id(y)",
        ),
        ("const f: &Int -> Bool := w => with(_ => w)(3);", "w"),
        (
            "const first: ∀(a: Lifetime). Ref(a)(Int) -> &Int -> Ref(a)(Int) := missing; const second: ∀(a: Lifetime). &Int -> Ref(a)(Int) -> Ref(a)(Int) := first;",
            "first",
        ),
        (
            "class Get: $ -> $ := T => (get: &Int -> T); instance Get(&Int) := (get := x => x);",
            "x",
        ),
    ] {
        let problem = "this might not last as long as the type of the function says";
        assert_problems(&format!("{GIVEN} {source}"), &[(problem, place)]);
    }
}

#[test]
fn lifetimes_can_be_left_out_if_only_one_fits() {
    let none = "nothing says how long this lasts, so it must name a lifetime, as in `Ref(a)(T)`";
    let several = "several lifetimes could fit here, so this must name one, as in `Ref(a)(T)`";
    for (source, problem, place) in [
        ("const R := &U8;", none, "&U8"),
        ("const R: $ -> $ := T => &T;", none, "&T"),
        ("type A := Option(&U8);", none, "&U8"),
        ("type Fn := (run: U8 -> &U8);", none, "&U8"),
        ("const f: U8 -> &U8 := missing;", none, "&U8"),
        ("const f: (&U8 -> U8) -> &U8 := missing;", none, "&U8"),
        ("const f: &U8 -> & &U8 := missing;", "", ""),
        ("const f: &U8 -> &Int -> &U8 := missing;", several, "&U8"),
        ("const f: &(&Int) -> &Int := missing;", several, "&Int"),
        (
            "const f: ∀(a: Lifetime). View(a)(U8) -> &Int -> &Bool := missing;",
            several,
            "&Bool",
        ),
        ("const f: &U8 -> (&Int -> &Bool) -> &U8 := missing;", "", ""),
        (
            "const f: ∀(a: Lifetime). View(a)(U8) -> &U8 := v => v.of;",
            "",
            "",
        ),
        ("type Both := (run: &U8 -> &U8);", "", ""),
        (
            "const f: U8 -> U8 := n => { type Local := (of: &Int); n };",
            none,
            "&Int",
        ),
        ("const f := (x: &Int) => x;", none, "(x: &Int) => x"),
        ("const f := (x: &Int) => x == 3;", "", ""),
        (
            "const same: &Int -> &Int := x => x; const f := same;",
            "",
            "",
        ),
    ] {
        let problems = [(problem, place)];
        let problems = if problem.is_empty() {
            &[][..]
        } else {
            &problems
        };
        assert_problems(&format!("{GIVEN} {source}"), problems);
    }
}
