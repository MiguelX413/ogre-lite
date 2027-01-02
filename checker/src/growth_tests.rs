use crate::tests::assert_problems;

#[test]
fn types_that_grow_with_every_call_are_errors() {
    for (source, name) in [
        (
            "const f: ∀T. T -> Int ~> Int := x => n => if n == 0 then 0 else f((x, 1))(n - 1);",
            "f",
        ),
        (
            "const f: ∀T. T -> Int ~> Int := x => n => f(Option::some(x))(n);",
            "f",
        ),
        (
            "const f: ∀T. T -> Int ~> Int := x => n => g(x)(n); const g: ∀T. T -> Int ~> Int := x
             => n => f((x, 1))(n);",
            "f",
        ),
        (
            "const f: ∀A. ∀B. A -> B ~> Int ~> Int := x => y => n => f(y)((x, 1))(n);",
            "f",
        ),
        (
            "const f: (T: $) -> T -> Int ~> Int := T => x => n => f(T × U8)((x, 1))(n);",
            "f",
        ),
        (
            "const f: (T: $) -> Int -> Int := T => n => f(Option(T))(n);",
            "f",
        ),
        ("const f: ∀T. &T -> Int -> Int := x => n => f(&x)(n);", "f"),
        (
            "type Nest: $ -> $ := T => (flat: T) ⨿ (deep: Box(Nest(T × T))); const size: ∀T.
             &Nest(T) -> Int := match { Nest::flat(_) => 1, Nest::deep(Box::new(rest)) =>
             size(rest) };",
            "size",
        ),
        (
            "class C: $ -> $ := T => (op: T -> Int); instance ∀T. C(Box(T)) := (op := x =>
             Box(Box(T))::op(Box::new(x)));",
            "Box(Box(T))::op",
        ),
        (
            "class C: $ -> $ := T => (op: ∀A. A -> T ~> Int); instance C(U8) := (op := x => n =>
             U8::op((x, 1))(n));",
            "U8::op",
        ),
        (
            "const f: ∀T. T -> Int ~> Int := x => n => { let g: ∀U. U -> Int ~> Int := y => m =>
             f((y, 1))(m); g(x)(n) };",
            "f",
        ),
        (
            "const f: ∀M where M is Monad. ∀A. M(A) -> IO(Unit) := m => f(M::pure(m));",
            "f",
        ),
        (
            "const f: ∀T. T -> Int ~> Int := x => n => loop((x, n))(match { (x, n) =>
             Step::done(f(Option::some(x))(n)) });",
            "f",
        ),
        (
            "const apply: ∀A. ∀B. (A -> B) -> A ~> B := f => x => f(x); const f: ∀T. T -> Int :=
             x => apply(f)((x, 1));",
            "f",
        ),
        (
            "const f: (M: $ -> $) -> Int -> Int := M => n => f(A => Option(M(A)))(n);",
            "f",
        ),
        (
            "const f: (M: $ -> $) -> Int -> Int := M => n => f(A => M(M(A)))(n);",
            "f",
        ),
        (
            "const f: (M: $ -> $) -> Int -> Int := M => n => f(A => Option(M(U8)))(n);",
            "f",
        ),
        (
            "type Fix: ($ -> $) -> $ := M => M(U8); const f: (T: $) -> Int -> Int := T => n =>
             f(Fix(A => Option(T)))(n);",
            "f",
        ),
    ] {
        let message =
            "each call needs a larger type here, so the function would need endlessly many types";
        assert_problems(source, &[(message, name)]);
    }
}

#[test]
fn functions_can_use_themselves_with_types_that_end() {
    for source in [
        "const f: ∀T. T -> Int ~> Int := x => n => g(x)(n); const g: ∀T. T -> Int ~> Int := x
             => n => f(x)(n);",
        "const f: ∀T. T -> Int ~> Int := _ => n => f((1, 2))(n);",
        "const f: ∀A. ∀B. A -> B ~> Int ~> Int := x => y => n => f(y)(x)(n);",
        "const f: (T: $) -> T -> Int ~> Int := T => x => n => f(T)(x)(n);",
        "const f: ∀(n: Nat). U(n) -> Int ~> Int := x => k => f(U(n +
             1)::wrapping_from(x))(k);",
        "const f: ∀(a: Lifetime). ∀T. Ref(a)(T) -> Int -> Int := x => n => f(x)(n);",
        "type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T))); const length:
             ∀T. &List(T) -> Int := match { List::empty() => 0, List::more(_, Box::new(rest)) =>
             1 + length(rest) };",
        "class C: $ -> $ := T => (op: T -> Int); instance ∀T where T is C. C(Box(T)) := (op
             := match { Box::new(x) => T::op(x) });",
        "class C: $ -> $ := T => (op: ∀A. A -> T ~> Int); instance C(U8) := (op := x => _ =>
             U16::op((x, 1))(3)); instance C(U16) := (op := _ => _ => 3);",
        "type OptionT: ($ -> $) -> $ -> $ := M => A => M(Option(A)); instance ∀M where M is
             Monad. Monad(OptionT(M)) := (pure := x => OptionT::new(M::pure(Option::some(x))),
             (>>=) := match { OptionT::new(m) => f => OptionT::new(m >>= match { Option::none()
             => M::pure(Option::none()), Option::some(x) => match { OptionT::new(r) => r }(f(x))
             }) });",
        "const id: ∀T. T -> T := x => x; const f: ∀T. T -> Option(Option(T)) := x =>
             id(Option::some(id(Option::some(id(x)))));",
        "const f: (M: $ -> $) -> Int -> Int := M => n => f(M)(n);",
        "const f: (M: $ -> $) -> Int -> Int := M => n => f(A => M(A))(n);",
        "const f: (M: $ -> $) -> Int -> Int := M => n => f(A => M(U8))(n);",
        "const f: (M: $ -> $) -> Int -> Int := M => n => f(A => A)(n);",
        "const f: (M: $ -> $ -> $) -> Int -> Int := M => n => f(A => B => M(B)(A))(n);",
        "const g: (M: $ -> $) -> Int -> Int := M => n => h(M(U8))(n); const h: (T: $) -> Int ->
             Int := T => n => g(A => T)(n);",
        "type Fix: ($ -> $) -> $ := M => M(U8); const f: (T: $) -> Int -> Int := _ => n =>
             f(Fix(A => Option(A)))(n);",
        // Only the compiler runs this.
        "const same: ∀T. (x: &T) -> Int -> Unit := x => n => ();
         const f: ∀T. &T -> Int -> Int := x => n => { claim same(&x)(n) == (); f(x)(n) };",
    ] {
        assert_problems(source, &[]);
    }
}
