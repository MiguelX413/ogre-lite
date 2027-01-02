use crate::tests::assert_problems;

const GIVEN: &str = "const c_abs: unsafe CInt -> CInt := foreign(\"abs\");
    const c_putchar: unsafe CInt -> IO(CInt) := foreign(\"putchar\");
    const c_free: unsafe Pointer(U8) -> IO(Unit) := foreign(\"free\");";
const UNSAFE: &str = "this function is unsafe, so it can only be called in `unsafe { }`";
const STATED: &str = "a foreign function needs a stated type such as `unsafe CInt -> IO(CInt)`";
const NAMED: &str = "`foreign` needs the name of a C function, as in `foreign(\"putchar\")`";
const UNPROVEN: &str = "nothing proves the condition on the result, since C doesn't check it";

#[test]
fn unsafe_functions_can_be_wrapped() {
    for source in [
        "const put: CInt -> IO(CInt) := c => unsafe { c_putchar(c) };",
        "const put: unsafe CInt -> IO(CInt) := c_putchar;",
        "const a: IO(Unit) := unsafe @{ let c <- c_putchar(65); let _ <- c_putchar(c); };",
        "const a: IO(CInt) := unsafe { c_putchar(65) >>= (c => c_putchar(c)) };",
        "const f: CInt -> CInt := n => { let g := unsafe { x => c_abs(x) }; g(n) };",
        // Any function works where an unsafe one is expected.
        "const f: (unsafe U8 -> U8) -> U8 := g => unsafe { g(3) }; const a: U8 := f(x => x);",
        "const f: unsafe U8 -> U8 := x => x; const a: U8 := unsafe { f(3) };",
        // Only the next arrow is unsafe.
        "const f: unsafe U8 -> U8 -> U8 := x => y => x; const a: U8 := unsafe { f(3) }(4);",
        "const f: U8 -> unsafe U8 -> U8 := x => y => x;
         const a: U8 := { let g := f(3); unsafe { g(4) } };",
        "const f: unsafe (n: Nat) -> U(n) -> U(n) := n => x => x;
         const a: U8 := unsafe { f(8) }(3);",
        "class Runs: $ -> $ := T => (run: unsafe T -> T); instance Runs(CInt) := (run := c_abs);
         const a: CInt := unsafe { CInt::run(3) };",
    ] {
        assert_problems(&format!("{GIVEN}{source}"), &[]);
    }
    // `foreign` can have another meaning.
    assert_problems("const foreign: U8 := 3; const a: U8 := foreign;", &[]);
}

#[test]
fn unsafe_functions_need_an_unsafe_block() {
    for (source, callee) in [
        ("const f: CInt -> CInt := n => c_abs(n);", "c_abs"),
        // The body of an unsafe function isn't a block of that kind.
        ("const f: unsafe CInt -> CInt := n => c_abs(n);", "c_abs"),
        (
            "const f: CInt -> CInt := n => unsafe { n } + c_abs(3);",
            "c_abs",
        ),
        ("const f: &(unsafe U8 -> U8) -> U8 := g => g(3);", "g"),
        (
            "const f: U8 -> unsafe U8 -> U8 := x => y => x; const a: U8 := f(3)(4);",
            "f(3)",
        ),
        (
            "const f: unsafe (n: Nat) -> U(n) -> U(n) := n => x => x; const a: U8 := f(8)(3);",
            "f",
        ),
        (
            "const f: Pointer(U8) -> IO(U8) := p => U8::read(p);",
            "U8::read",
        ),
        (
            "const f: ∀T where T is Foreign. Pointer(T) -> T -> IO(Unit) := p => x =>
                 T::write(p)(x);",
            "T::write(p)",
        ),
    ] {
        assert_problems(&format!("{GIVEN}{source}"), &[(UNSAFE, callee)]);
    }
    for (source, message, text) in [
        (
            "const f: CInt -> CInt := c_abs;",
            "expected `I32 -> I32`, found `unsafe I32 -> I32`",
            "c_abs",
        ),
        (
            "const a: IO(CInt) := unsafe { IO::pure(65) >>= c_putchar };",
            "expected `_ ~> IO(_)`, found `unsafe I32 -> IO(I32)`",
            "c_putchar",
        ),
        (
            "const f: (unsafe (n: Nat) -> U(n)) -> Unit := _ => ();
             const g: (n: U8) -> U8 := n => n; const a: Unit := f(g);",
            "expected `unsafe (n: Nat) -> U(n)`, found `U8 -> U8`",
            "g",
        ),
    ] {
        assert_problems(&format!("{GIVEN}{source}"), &[(message, text)]);
    }
}

#[test]
fn foreign_functions_state_what_c_can_pass() {
    for source in [
        "const f: unsafe Unit -> Unit := foreign(\"f\");",
        "const f: unsafe (to: Pointer(U8)) × (from: &U8) × CSize -> Pointer(U8) := foreign(\"f\");
         const g: U8 -> Pointer(U8) := n =>
             unsafe { f(to := Pointer::new(address := 0), from := &n, 1) };",
        "const free: ∀T. unsafe Pointer(T) -> IO(Unit) := foreign(\"free\");
         const f: Pointer(Int) -> IO(Unit) := p => unsafe { free(p) };",
        // The caller proves this condition.
        "const f: unsafe (n: CInt) where n > 0 -> CInt := foreign(\"f\");
         const g: CInt -> CInt := n => if n > 0 then unsafe { f(n) } else 0;",
        "type Node := (next: Pointer(Node)); instance Foreign(Node);
         const f: unsafe Node -> IO(Node) := foreign(\"f\");",
        "type Buffer := (start: Pointer(U8)); instance Foreign(Buffer);
         instance Drop(Buffer) := (drop := buffer => unsafe { c_free(*buffer.start) });
         const c_malloc: unsafe CSize -> IO(Buffer) := foreign(\"malloc\");
         const f: IO(Unit) := unsafe @{
             let buffer <- c_malloc(8); U8::write(U8::offset(buffer.start)(3))(1); };",
        "type Wrap: $ -> $ := T => T; instance ∀T where T is Foreign. Foreign(Wrap(T));
         const f: unsafe Wrap(U8) -> CInt := foreign(\"f\");",
        "const f: U8 -> U8 := n => { let g: unsafe U8 -> U8 := foreign(\"g\"); unsafe { g(n) } };",
        "const is_null: ∀T. Pointer(T) -> Bool := p => p == Pointer::new(address := 0);",
    ] {
        assert_problems(&format!("{GIVEN}{source}"), &[]);
    }
    for (ty, message) in [
        ("CInt -> CInt", STATED),
        ("CInt", STATED),
        ("unsafe Int -> CInt", "`Int` has no instance of `Foreign`"),
        ("unsafe CInt -> U24", "`U24` has no instance of `Foreign`"),
        (
            "unsafe CInt -> CInt -> CInt",
            "`I32 -> I32` has no instance of `Foreign`",
        ),
        (
            "unsafe (U8 × U8) × U8 -> U8",
            "`U8 × U8` has no instance of `Foreign`",
        ),
        (
            "unsafe &CInt -> &CInt",
            "`&I32` has no instance of `Foreign`",
        ),
        ("unsafe &Int -> CInt", "`Int` has no instance of `Foreign`"),
        ("∀T. unsafe T -> Unit", "`T` has no instance of `Foreign`"),
        ("unsafe CInt -> IO((n: CInt) where n > 0)", UNPROVEN),
        ("unsafe (n: CInt) -> (m: CInt) where m > n", UNPROVEN),
    ] {
        let source = format!("const f: {ty} := foreign(\"f\");");
        assert_problems(&source, &[(message, "foreign(\"f\")")]);
    }
    for (source, message, text) in [
        ("const f := foreign(\"f\");", STATED, "foreign(\"f\")"),
        ("const f: U8 := foreign;", NAMED, "foreign"),
        ("const f: unsafe U8 -> U8 := foreign(3);", NAMED, "(3)"),
        (
            "const f: unsafe U8 -> U8 := foreign(\"two words\");",
            NAMED,
            "(\"two words\")",
        ),
        (
            "const f: unsafe U8 -> U8 := foreign(\"\");",
            NAMED,
            "(\"\")",
        ),
        (
            "type Pair := U8 × U8; instance Foreign(Pair);",
            "`U8 × U8` has no instance of `Foreign`",
            "Foreign(Pair)",
        ),
        (
            "instance Foreign(U24) := ();",
            "only a `type` can have `Foreign`, without a value, as in `instance Foreign(Type);`",
            "Foreign(U24)",
        ),
    ] {
        assert_problems(source, &[(message, text)]);
    }
}

#[test]
fn nothing_is_known_about_what_c_returns() {
    let twice = "const f: CInt -> Unit := n => { claim unsafe { c_abs(n) == c_abs(n) }; };";
    assert_problems(&format!("{GIVEN}{twice}"), &[]);
    for (source, message, text) in [
        (
            "const f: CInt -> Unit := n => { claim unsafe { c_abs(n) >= 0 }; };",
            "this claim can't be proven",
            "unsafe { c_abs(n) >= 0 }",
        ),
        (
            "const width: unsafe Unit -> CInt := foreign(\"f\");
             const f: U(if unsafe { width() } == 3 then 8 else 9) -> Unit := _ => ();",
            "this type needs a value that is only known at run time",
            "U(if unsafe { width() } == 3 then 8 else 9) -> Unit",
        ),
    ] {
        assert_problems(&format!("{GIVEN}{source}"), &[(message, text)]);
    }
}
