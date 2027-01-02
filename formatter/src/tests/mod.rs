mod random;

use super::*;
use parser::DiagnosticKind;

/// Checks the result, and that formatting it again changes nothing.
fn check(source: &str, expected: &str) {
    let formatted = format(source).unwrap();
    assert_eq!(formatted, expected, "{source}");
    assert_eq!(format(&formatted).unwrap(), expected, "again: {source}");
}
/// Checks text that is already formatted.
fn unchanged(source: &str) {
    check(source, source);
}

#[test]
fn spaces_follow_one_style() {
    check(
        "const  f:U24->U24:=( n:U24 )=>{n*-1+g( n )( 1,2 , )[ 0 ] . x} ;",
        "const f: U24 -> U24 := (n: U24) => { n * -1 + g(n)(1, 2)[0].x };\n",
    );
    check(
        "type T:$->$:=A=>( a:A )⨿( b:Unit );class C:$->$:=A=>( (+):A );",
        "type T: $ -> $ := A => (a: A) ⨿ (b: Unit);\nclass C: $ -> $ := A => ((+): A);\n",
    );
    check(
        "const a:=@  {let x<-b;ret  x ;};const c:=@{ret;};const d:=( );const e:={ };",
        "const a := @{\n    let x <- b;\n    ret x;\n};\nconst c := @{\n    ret;\n};\n\
         const d := ();\nconst e := {};\n",
    );
    unchanged("const a := f()(1)::b.0.1;\n");
}

#[test]
fn tokens_that_would_merge_stay_apart() {
    unchanged("const a := - -1 + + +2;\n");
    unchanged("const a := & &b == &b & &c;\n");
    unchanged("const a := * *b * *c;\n");
    unchanged("const a := - 2 ** 2 + -2 ** 2 - -2 - - 2 + -a ** +2;\n");
    check(
        "const a := b-2 + b -2 + -/**/2;",
        "const a := b - 2 + b - 2 + - /**/ 2;\n",
    );
    unchanged("const a := -+1 < -b;\n");
    unchanged("const a := 1 .0;\n");
    unchanged("const a := 0x1.0;\n");
    unchanged("const a := ∀T where n.0. T;\n");
}

#[test]
fn unsafe_stays_with_its_arrow_or_block() {
    check(
        "const a:unsafe  A->B->unsafe C->D:=b=>unsafe{c(b)};const e:=unsafe@{d;};",
        "const a: unsafe A -> B -> unsafe C -> D := b => unsafe { c(b) };\n\
         const e := unsafe @{\n    d;\n};\n",
    );
    unchanged(
        "const long_enough_to_need_several_lines: unsafe SomeVeryLongTypeName\n    \
         -> AnotherVeryLongTypeName\n    -> unsafe YetAnotherVeryLongTypeName\n    \
         -> TheLastVeryLongTypeName := a;\n",
    );
}

#[test]
fn spellings_are_kept() {
    unchanged("const A := ∀T. T × T ⨿ T;\nconst B := forall T. T >< T <+> T;\n");
    unchanged("const a ≔ b ∧ c ∨ ¬d && e || !f;\n");
}

#[test]
fn parentheses_are_kept() {
    unchanged("const a := ((b * c)) + (d);\nconst B := ((x: A)) -> (B × C) × D;\n");
}

#[test]
fn long_bodies_move_below() {
    unchanged(
        "const compose_functions: (U24 -> U24) -> (U24 -> U24) -> (U24 -> U24) -> U24 -> U24 :=\n    \
         f => g => h => x => f(g(h(x)));\n",
    );
    unchanged(
        "const a: Aaaaaaaaaaaaaaaaaaaaaaaaaaaa -> Aaaaaaaaaaaaaaaaaaaaaaaaaaaa := first => second =>\n    \
         first_function(first) + second_function(second) + third_function(first) + last_function(1);\n",
    );
}

#[test]
fn operators_start_split_lines() {
    unchanged(
        "class Monad: ($ -> $) -> $ := M =>\n    \
         (pure: ∀A. A -> M(A))\n    \
         × ((>>=): ∀A. ∀B. M(A) -> (A -> M(B)) -> M(B))\n    \
         × ((>>): ∀A. ∀B. M(A) -> M(B) -> M(B));\n",
    );
    let long = "some_function(long_name)";
    unchanged(&format!(
        "const a := {{\n    let b := 1;\n    {long}\n        + {long} * {long}\n        \
         - {long}\n        - {long}\n}};\n"
    ));
}

#[test]
fn defaults_follow_their_types() {
    check(
        "class A:=T=>(a:T)×(b:T->T:=x=>x);",
        "class A := T => (a: T) × (b: T -> T := x => x);\n",
    );
    unchanged(
        "class Monad: ($ -> $) -> $ := M =>\n    \
         (pure: ∀A. A -> M(A))\n    \
         × ((>>=): ∀A. ∀B. M(A) -> (A -> M(B)) -> M(B))\n    \
         × ((>>): ∀A. ∀B. M(A) -> M(B) -> M(B) := first => second => first >>= (_ => second));\n",
    );
}

#[test]
fn long_lists_have_a_line_for_each_part() {
    let long = "a_rather_long_argument_name";
    unchanged(&format!(
        "const a := some_function(\n    {long},\n    {long},\n    {long},\n    {long},\n);\n"
    ));
}

#[test]
fn match_closures_have_their_own_lines() {
    check(
        "const a:=match{0=>1,_=>0}(5);const b := match {};",
        "const a := match {\n    0 => 1,\n    _ => 0,\n}(5);\nconst b := match {};\n",
    );
}

#[test]
fn conditionals_split_every_branch_together() {
    let long = "a_rather_long_function_name(x)";
    unchanged(&format!(
        "const a := x =>\n    if x < 1 then {long}\n    else if x < 2 then {long}\n    else {long};\n"
    ));
    unchanged(&format!(
        "const a :=\n    {long}\n    if x < 1\n    else {long}\n    if x < 2\n    else {long};\n"
    ));
    check(
        "const a:=@{if b then @{c;} else if d then @{e;} else @{} @{f;} if g else @{h;}};",
        "const a := @{\n    if b then @{\n        c;\n    } else if d then @{\n        e;\n    } else @{}\n    \
         @{\n        f;\n    } if g else @{\n        h;\n    }\n};\n",
    );
}

#[test]
fn else_if_chains_are_always_split() {
    check(
        "const a := x => if x < 0 then 0 else if x == 0 then 1 else 2;",
        "const a := x =>\n    if x < 0 then 0\n    else if x == 0 then 1\n    else 2;\n",
    );
    check(
        "const a := if b then { c } else if d then { e } else { f };",
        "const a :=\n    if b then { c }\n    else if d then { e }\n    else { f };\n",
    );
    unchanged("const a := if b then c else d;\n");
}

#[test]
fn instances_have_a_line_for_each_operation() {
    check(
        "instance Num(Bool) := ((+) := a => b => a != b, zero := false);",
        "instance Num(Bool) := (\n    (+) := a => b => a != b,\n    zero := false,\n);\n",
    );
    // A comma would make this an error.
    check(
        "instance Zero(Bool):=(zero:=false);",
        "instance Zero(Bool) := (\n    zero := false\n);\n",
    );
    check(
        "instance   Eq( Meters ) ;instance ∀T . Eq(Box(T));",
        "instance Eq(Meters);\ninstance ∀T. Eq(Box(T));\n",
    );
    unchanged("instance Zero(Bool) := other;\nconst point := (x := 1, y := 2);\n");
}

#[test]
fn last_closures_stay_beside_their_call() {
    unchanged("const a := run(x => {\n    let y := x;\n    y\n});\n");
    unchanged("const a := first >>= x => @{\n    print(x);\n};\n");
}

#[test]
fn blank_lines_have_a_limit() {
    check(
        "\n\n\nconst a := 1;\n\n\n\n\nconst b := {\n\n\n let c := 1;\n\n\n\n c\n\n};\n\nconst d := 2;const e := 3;\n\n",
        "const a := 1;\n\n\nconst b := {\n    let c := 1;\n\n    c\n};\n\nconst d := 2;\nconst e := 3;\n",
    );
    check("\n\n", "");
}

#[test]
fn comments_keep_their_places() {
    unchanged(
        "# first\n\n\n/// second\nconst a := 1;    # after a\n# between\n\nconst b := {    // open\n    \
         # above c\n    let c := 1;    /* one */ # two\n\n    # above d\n    d\n    # last\n};\n\n# end\n",
    );
    check(
        "const a := f( /* one */ x /* two */, y /* three */ );#   \nconst b := (/* four */);",
        "const a := f(/* one */ x /* two */, y /* three */);    #\nconst b := ( /* four */ );\n",
    );
    unchanged("const a := (\n    1,    # one\n    2,    # two\n    # three\n);\n");
    check(
        "const a := (1, # one\n 2 # two\n);",
        "const a := (\n    1,    # one\n    2,    # two\n);\n",
    );
    unchanged("const a :=    # why\n    1;\n");
    unchanged("const a :=\n    # why\n    1;\n");
    unchanged("# only a comment\n");
}

#[test]
fn text_inside_literals_and_comments_is_kept() {
    unchanged("/* one\n  two  \n\tthree */\nconst a := \"b  \n  c\";\n");
}

#[test]
fn line_ends_become_new_lines() {
    check(
        "const a := 1;\r\n# b\r\nconst c := 2;\rconst d := 3;",
        "const a := 1;\n# b\nconst c := 2;\nconst d := 3;\n",
    );
}

#[test]
fn files_with_errors_are_not_formatted() {
    let Err(FormatError::Syntax(diagnostics)) = format("const a := ;") else {
        panic!("expected a syntax error");
    };
    assert_eq!(diagnostics[0].kind, DiagnosticKind::ExpectedExpression);
    unchanged("const a := {\n    claim b < c;\n    b\n};\n");
    // A statement after `ret` is only a warning.
    unchanged("const a := @{\n    ret;\n    b;\n};\n");
}

#[test]
fn long_inputs_do_not_overflow_the_stack() {
    let sum = format!("const a := 1{};", " + 1".repeat(20_000));
    assert_eq!(format(&sum).unwrap().lines().count(), 20_002);
    let calls = format!("const a := f{};", "(1)".repeat(20_000));
    assert_eq!(format(&format(&calls).unwrap()), format(&calls));
}
