use crate::tests::assert_problems;

const GIVEN: &str = "const missing: ∀T. T := missing;
    const look: &Int -> Bool := missing; const both: &Int -> Int -> Bool := missing;
    const eat: Int -> Unit := missing; const close: U32 -> IO(Unit) := missing;
    type File := (handle: U32) × (name: Int);
    instance Drop(File) := (drop := file => close(*file.handle));
    type View: Lifetime -> $ := a => (of: Ref(a)(Int));
    const view: ∀(a: Lifetime). Ref(a)(Int) -> View(a) := x => View::new((of := x));
    type Guard: Lifetime -> $ := a => (of: Ref(a)(Int));
    instance ∀(a: Lifetime). Drop(Guard(a)) := (drop := _ => IO::pure(()));
    const guard: ∀(a: Lifetime). Ref(a)(Int) -> Guard(a) := x => Guard::new((of := x));
    type Maybe: $ -> $ := T => Option(T);";

#[test]
fn types_can_run_code_when_a_value_is_freed() {
    for source in [
        "instance ∀T. Drop(Maybe(T)) := (drop := _ => IO::pure(()));",
        "const f: File -> Bool := file => look(&file.name);",
        // This is a copy, so the file is still whole.
        "const f: File -> U32 := file => file.handle;",
        "const f: &File -> U32 := match { File::new((handle := h, name := _)) => *h };",
        "const f: File -> File × Bool := file => { let ok := look(&file.name); (file, ok) };",
        "const f: Option(File) -> Int := match {
             Option::some(file) => Int::clone(&file.name), Option::none() => 0 };",
        // The value is freed before `x` is given away, or doesn't look at `x` then.
        "const f: Int -> Bool := x => {
             let ok := { let g := guard(&x); look(g.of) }; let _ := eat(x); ok };",
        "const f: Int -> Bool := x => { let g := guard(&x); let _ := g; let _ := eat(x); true };",
        "const f: Int -> Bool := x => { let v := view(&x); let _ := eat(x); true };",
        "const f: Int -> Bool := x => {
             let r := &x; let later := (_: Unit) => look(r); let _ := eat(x); true };",
    ] {
        assert_problems(&format!("{GIVEN} {source}"), &[]);
    }
}

#[test]
fn values_with_drop_cannot_be_taken_apart() {
    for (source, place) in [
        ("const f: File -> Int := file => file.name;", "file.name"),
        ("const f: File × U8 -> Int := p => p.0.name;", "p.0.name"),
        (
            "const f: File -> Int := match { File::new((handle := _, name := n)) => n };",
            "File::new((handle := _, name := n))",
        ),
        (
            "type Outer := File; const f: Outer -> File := match { Outer::new(file) => file };
             const g: Outer -> Int := o => o.name;",
            "o.name",
        ),
    ] {
        let problem = "`File` has `Drop`, so its values can't be taken apart";
        assert_problems(&format!("{GIVEN} {source}"), &[(problem, place)]);
    }
}

#[test]
fn values_are_there_until_what_borrows_them_is_freed() {
    for (source, name, place) in [
        (
            "const f: Int -> Bool := x => { let kept := guard(&x); let _ := eat(x); true };",
            "`kept`",
            "kept",
        ),
        (
            "const f: Int -> Bool := x => {
                 let kept := Option::some((3, guard(&x))); let _ := eat(x); true };",
            "`kept`",
            "kept",
        ),
        // Only one branch gives it away, so the other one frees it.
        (
            "const f: Int × Bool -> Bool := (x, c) => { let kept := guard(&x);
                 if c then { let _ := kept; true } else { let _ := eat(x); false } };",
            "`kept`",
            "kept",
        ),
        (
            "const f: Int -> Bool := x => { let r := &guard(&x); let _ := eat(x); true };",
            "this",
            "guard(&x)",
        ),
        // The type of a function doesn't say what is in it.
        (
            "const f: Int -> Bool := x => { let kept := both(&x); let _ := eat(x); true };",
            "`kept`",
            "kept",
        ),
    ] {
        let problem = format!("`x` was given away before {name}, which borrows it, is freed");
        assert_problems(&format!("{GIVEN} {source}"), &[(&problem, place)]);
    }
}

#[test]
fn instances_of_drop_are_for_every_value_of_a_type() {
    let whole = "only a whole `type` can have `Drop`, as in `instance ∀T. Drop(Type(T))`";
    let called = "`drop` runs by itself when a value is freed, so it can't be called";
    for (source, problem, place) in [
        (
            "instance Drop(Maybe(U8)) := (drop := _ => IO::pure(()));",
            whole,
            "Drop(Maybe(U8))",
        ),
        (
            "instance ∀T where T is Eq. Drop(Maybe(T)) := (drop := _ => IO::pure(()));",
            whole,
            "∀T where T is Eq. Drop(Maybe(T))",
        ),
        (
            "instance Drop(Int) := (drop := _ => IO::pure(()));",
            whole,
            "Drop(Int)",
        ),
        (
            "instance ∀T. Drop(&T) := (drop := _ => IO::pure(()));",
            whole,
            "∀T. Drop(&T)",
        ),
        (
            "type Id := U8; instance Clone(Id); instance Copy(Id);
             instance Drop(Id) := (drop := _ => IO::pure(()));",
            "a type with `Copy` can't have `Drop`, which would run for every copy",
            "Drop(Id)",
        ),
        (
            "type Id := U8; instance Drop(Id);",
            "the contents run their own `drop` already, so this needs one of its own",
            "Drop(Id)",
        ),
        (
            "const f: File -> IO(Unit) := file => @{ File::drop(&file); };",
            called,
            "File::drop",
        ),
        (
            "const f: ∀T where T is Drop. &T -> IO(Unit) := x => Drop(T)::drop(x);",
            called,
            "Drop(T)::drop",
        ),
    ] {
        assert_problems(&format!("{GIVEN} {source}"), &[(problem, place)]);
    }
}
