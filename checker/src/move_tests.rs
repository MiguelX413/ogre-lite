use crate::tests::assert_problems;

const ACTIONS: &str =
    "const read: IO(Int) := IO::pure(5); const show: Int -> IO(Unit) := _ => IO::pure(());
    const look: &Int -> IO(Unit) := _ => IO::pure(());";

#[test]
fn values_can_be_used_until_they_are_given_away() {
    for source in [
        "const f: U8 -> U8 := n => n + n * n;",
        "const f: U8 × Bool -> (U8 × Bool) × (U8 × Bool) := p => (p, p);",
        "const f: Int -> Bool := n => n == n && n < 5 && 1 < n < 9;",
        "const f: Int -> Int := n => Int::clone(&n) + n;",
        "const f: Int -> Int := n => if n > 3 then n else n + 1;",
        "const f: Int -> Int := n => match { 0 => n, _ => n + 1 }(5);",
        "const f: Int -> Int := n => { let r := &n; let m := Int::clone(r); if *(&true) then m else n };",
        "const f: &Int -> Bool := r => { let s := r; r == s };",
        "const f: ∀T where T is Copy. T -> T × T := x => (x, x);",
        "const f: ∀T where T is Copy. T -> Option(T) × Option(T) := x => { let o := Option::some(x); (o, o) };",
        "type Two := (a: U8) × (b: U8); instance Clone(Two); instance Copy(Two);
         const f: Two -> Two × Two := t => (t, t);",
        // Constants make new values.
        "const big: Int := 5; const f: Unit -> Int := () => big + big;",
        // The parts of a product can be given away one by one.
        "type Two := (a: Int) × (b: Int); const f: Two -> Int := t => t.a + t.b;",
        "const f: (Int × Int) × Int -> Int × Int := p => (p.1, p.0.1);",
        // What only the compiler runs isn't a use.
        "const f: Int -> Int := n => { let m := n; claim n == n; trust n > 2; m };",
        "const proof: (n: Int) -> Unit where n == n := _ => (); const f: Int -> Int := n => { proof(n); n };",
        // These are known when compiling.
        "const f: ∀(n: Nat). U(n) -> Int := _ => n + n;",
        "const f: (n: Nat) -> U(n) -> Int := n => _ => n + n;",
    ] {
        assert_problems(source, &[]);
    }
}

#[test]
fn values_cannot_be_used_after_they_were_given_away() {
    for (source, name) in [
        ("const f: Int -> Int := n => n + n;", "n"),
        ("const f: ∀T. T -> T × T := x => (x, x);", "x"),
        ("const f: Int -> Bool := n => { let m := n; m == n };", "n"),
        ("const f: Int -> Bool := n => { let m := n; &n == m };", "n"),
        (
            "const f: Bool -> Int -> Int × Int := b => n => (if b then n else 1, n);",
            "n",
        ),
        (
            "const f: Bool -> Int -> Int := b => n => { let c := b && n + 1 == 2; if c then n else 0 };",
            "n",
        ),
        (
            "const f: U8 -> Int -> Int := b => n => { let m := match { 0 => 1, _ => n }(b); m + n };",
            "n",
        ),
        (
            "const f: Int -> Int := n => match { 0 => 1, _ => n }(n);",
            "n",
        ),
        (
            "const f: Int × Int -> Int := p => { let q := p; p.0 };",
            "p.0",
        ),
        (
            "const f: Int × Int -> Int × Int := p => { let a := p.0; p };",
            "p",
        ),
        (
            "const f: (Int × Int) × Int -> Int := p => { let (a, b) := p.0; a + b + p.0.1 };",
            "p.0.1",
        ),
        (
            "const f: (U8 -> U8) -> U8 := g => { let h := g; g(1) };",
            "g",
        ),
        ("const f: (U8 ~> U8) -> U8 := g => g(g(1));", "g"),
        ("const f: (U8 ~> U8) -> U8 := g => g(1) + g(2);", "g"),
        ("const f: ∀T where T is Add. T -> T := x => x + x;", "x"),
        // Looking at a new value made from it takes it too.
        (
            "const f: Int -> Bool := n => { let b := &{ n } == 1; b && n == 1 };",
            "n",
        ),
    ] {
        let place = name.split('.').next().unwrap();
        let message = format!("`{place}` was already given away");
        let found = crate::tests::problems(source);
        let errors: Vec<_> = found
            .iter()
            .filter(|(message, _)| message != "this name is never used")
            .map(|(message, text)| (message.as_str(), *text))
            .collect();
        assert_eq!(errors, [(message.as_str(), name)], "{source}");
    }
}

#[test]
fn functions_take_what_they_use() {
    for source in [
        "const f: ∀A. ∀B. A -> B ~> A × B := x => y => (x, y);",
        "const f: ∀A where A is Copy. ∀B. A -> B -> A × B := x => y => (x, y);",
        "const f: Int -> Int -> Bool := a => b => a == b;",
        "const f: Int -> Int ~> Int ~> Int := a => b => c => a + b + c;",
        "const f: (U8 -> U8) -> U8 -> U8 := g => x => g(g(x));",
        "const f: (U8 -> U8) -> (U8 -> U8) ~> U8 -> U8 := g => h => x => g(h(x));",
        "const f: &(U8 -> U8) -> &(U8 -> U8) -> U8 -> U8 := g => h => x => g(h(x));",
        "const f: Int -> Bool := n => { let r := &n; let same := m => m == r; same(1) && same(2) && n == 3 };",
        "const f: Int -> Int := n => { let add := m => m + n; add(1) };",
        // Only the part that is used is taken.
        "const f: Int × Int -> Int × Int := p => { let g := n => n + p.0; (g(1), p.1) };",
        // Called right away, a closure or `match` doesn't take anything.
        "const f: Int -> Int := n => { let b := (m => m == n)(5); if b then n else 0 };",
        "const f: U8 -> Int -> Int := b => n => { let c := match { 0 => true, _ => n == 2 }(b); if c then n else 0 };",
        // The arrow of an operator follows from what it works on.
        "const f: U8 -> U8 -> U8 := (+); const g: Int -> Int ~> Int := (*); const h: Int ~> Int := (-)(1);",
        "const f: ∀T where T is Add && T is Copy. T -> T -> T := (+); const g: ∀T where T is Add. T -> T ~> T := (+);",
        "const f: Int -> Option(Int ~> Int) := n => Option::some(m => m + n);",
    ] {
        assert_problems(source, &[]);
    }
    for (source, message, text) in [
        (
            "const f: ∀A. ∀B. A -> B -> A × B := x => y => (x, y);",
            "this gives away `x`, so the type of `y => …` needs `~>`",
            "x",
        ),
        (
            "const f: Int -> Int -> Int ~> Int := a => b => c => a + b + c;",
            "this gives away `a`, so the type of `b => …` needs `~>`",
            "a",
        ),
        (
            "const f: Int -> U8 -> Int := n => match { 0 => 1, _ => n };",
            "this gives away `n`, so the type of `match { … }` needs `~>`",
            "n",
        ),
        (
            "const f: Int -> Int := n => { let add := m => m + n; add(1) + add(2) };",
            "`add` was already given away",
            "add",
        ),
        (
            "const f: Int -> Bool := n => { let same := m => m == n; same(1) && n == 3 };",
            "`n` was already given away",
            "n",
        ),
        (
            "const f: Int -> Int -> Int := (+);",
            "this gives its first argument away, so it needs `~>` after that",
            "(+)",
        ),
        (
            "const f: &(U8 ~> U8) -> U8 := g => g(1);",
            "this isn't a function, but has type `&(U8 ~> U8)`",
            "g",
        ),
    ] {
        assert_problems(source, &[(message, text)]);
    }
}

#[test]
fn actions_run_once() {
    for source in [
        "const f: Int -> IO(Unit) := n => @{ look(&n); show(n); };",
        "const f: Int -> IO(Unit) := n => @{ if n > 0 then @{ look(&n); show(1); } show(n); };",
        "const f: Int -> IO(Int) := n => @{ let m <- read; ret m + n; };",
        "const f: Int -> IO(Int) := n => read >>= m => IO::pure(m + n);",
        "const f: (Unit -> IO(Unit)) -> IO(Unit) := make => @{ make(); make(); };",
        "const f: IO(Unit) := @{ let a <- read; let b <- read; show(a); show(b); };",
        "const f: ∀M where M is Monad. ∀A. M(A) -> (A ~> M(A)) ~> M(A) := a => next => a >>= next;",
    ] {
        assert_problems(&format!("{ACTIONS} {source}"), &[]);
    }
    for (source, name) in [
        ("const f: IO(Unit) -> IO(Unit) := a => @{ a; a; };", "a"),
        (
            "const f: Int -> IO(Unit) := n => @{ show(n); show(n); };",
            "n",
        ),
        (
            "const f: IO(Unit) := @{ let n <- read; show(n); show(n); };",
            "n",
        ),
        // An action that doesn't run right away takes what it uses.
        (
            "const f: Int -> IO(Unit) := n => @{ let later := @{ look(&n); }; show(n); later; };",
            "n",
        ),
        (
            "const f: Int -> IO(Int) := n => read >>= m => IO::pure(m + n) >>= k => IO::pure(k + n);",
            "n",
        ),
    ] {
        let message = format!("`{name}` was already given away");
        assert_problems(&format!("{ACTIONS} {source}"), &[(&message, name)]);
    }
}
