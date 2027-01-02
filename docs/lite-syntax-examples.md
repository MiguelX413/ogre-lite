# Ogre Lite syntax examples

The tests parse this program and resolve its names. `Text`, `print`, `print_blank`,
`read_number` and `show` don't exist yet; they stand for a future library.

```ogre
# `const` names values and types alike. These hide the ones in the standard file, which are
# defined the same way.
const Bool := U1;
const true: Bool := 1;
const false: Bool := 0;

# Type names start uppercase; value names start lowercase or with underscores.
const _enabled: Bool := true;

# Integers can have any width.
const small: U3 := 5;
const negative: I13 := -7;
const wide: U257 := 42;

# A function takes one argument. Returning another function takes a second one.
const add: U24 -> U24 -> U24 := x => y => x + y;
const add_grouped: U24 -> U24 -> U24 := x => (y => x + y);

# An argument can state its own type. Braces are only needed for several steps.
const subtract := (x: I24) => (y: I24) => x - y;
const multiply := (x: U24) => (y: U24) => { x * y };

# Passing only the first argument gives a function that takes the second.
const add_one: U24 -> U24 := add(1);
const call_examples: Unit -> U24 := () => {
    let a := add(2)(3);
    let add_five := add(5);
    let b := add_five(3);
    let c := add_one(4);
    a + b + c
};

# A closure can use the names around it, even after it is returned.
const make_adder: U24 -> U24 -> U24 := x => y => x + y;
const captured_local: U24 -> U24 -> U24 := x => {
    let base := x;
    y => base + y
};

# Functions can take functions.
const apply: (U24 -> U24) -> U24 -> U24 := operation => x => operation(x);
const increment: U24 -> U24 := x => x + 1;
const call_apply: Unit -> U24 := () => apply(increment)(7);

# A comma makes a tuple, which is a single argument.
const pair_up: U24 -> U24 × U3 := x => (x, 2);
const nested_tuple: Unit -> (U24 × U24) × U24 := () => ((1, 2), 3);
const pass_tuple: Unit -> U24 × U3 := () => same_pair(1, 2);
const same_pair := (pair: U24 × U3) => pair;

# An argument in the shape of a tuple takes it apart, and so can `let`.
const swap: U24 × U3 -> U3 × U24 := (a, b) => (b, a);
const first: U24 × U3 -> U24 := (a: U24, _) => a;
const sum_nested: (U24 × U24) × U24 -> U24 := numbers => {
    let ((a, b), c) := numbers;
    a + b + c
};

# Types are ordinary expressions, so type arguments are calls.
const Word := U(24);
const Wide := U(24 * 2 + 1);

# A function can take and return types. `$` is the type of ordinary types.
const Endo: $ -> $ := T => T -> T;
const decrement: Endo(U24) := x => x - 1;

# Names above types start with `$`.
const $Wrapper := $ -> $;
const ApplyTo: $Wrapper -> $ -> $ := F => T => F(T);

# `∀` means "for any". The type isn't passed, because the function doesn't use it.
const identity: ∀T. T -> T := x => x;
const twice: forall T. (T -> T) -> T -> T := f => x => f(f(x));
const double: ∀(n: Nat). U(n) -> U(n) := x => x + x;
const call_generic: Unit -> U24 := () => twice(decrement)(double(5));

# A constraint is part of a type. Its condition is a Bool that can use the names before it.
const is_nonzero: U24 -> Bool := n => n != 0;
const NonZero := (n: U24) where is_nonzero(n);
const Even := (n: U24) where n % 2 == 0;
const divide: U24 -> NonZero -> U24 := a => b => a / b;
const halve: (n: U24) where is_nonzero(n) -> U24 := n => n / 2;

# The caller can validate with the same condition.
const divide_or_zero: U24 -> U24 -> U24 := a => b =>
    if is_nonzero(b) then divide(a)(b) else 0;

# Naming an argument lets the rest of the type refer to it.
const monus: (a: U24) -> (b: U24) where b <= a -> U24 := a => b => a - b;

# An instance supplies the operations of a class for a type. `Add` has `+` and `zero`.
instance Add(U24 × U24) := (
    (+) := (a, b) => (c, d) => (a + c, b + d),
    zero := (0, 0),
);
const add_zero: ∀T where T is Add. T -> T := x => T::zero + x;
# This one takes them over from `U24`.
instance Eq(UserId);
class Default: $ -> $ := T => (default: T);
instance Default(U24) := (default := 0);
const sum: ∀T where T is Add. T -> T ~> T := x => y => x + y;
const moved: U24 × U24 := (1, 2) + (3, 4);

# An operator in parentheses is an ordinary function.
const add_ten: U24 -> U24 := (+)(10);

# `type` declares a type distinct from every other, where `const` only names one.
type UserId := U24;
type Boxed: $ -> $ := T => T;
const user := UserId::new(5);
const user_number: UserId -> U24 := UserId::new(number) => number;

# A product holds a value of each type, and its parts can be named.
const point: U24 × Bool := (1, true);
const nested: (U24 >< Bool) >< U3 := ((1, true), 2);
type Point := (x: U24) × (y: U24);
const start := Point::new(x := 1, y := 2);
const across := start.x;

# A product can have a single part if it has a name.
type Meters := (length: U24);
const far := Meters::new(length := 500);
const distance := far.length;

# Every part has a position, whether or not it has a name.
const also_across := start.0;
const deep: Bool := nested.0.1;
type Range := (low: U24) × (high: U24) where low <= high;
const flip: Point -> Point := Point::new(x := a, y := b) => Point::new(x := b, y := a);

# A sum holds a value of one of the types.
type Color := (red: Unit) ⨿ (green: Unit) <+> (blue: Unit);
type Option: $ -> $ := T => (none: Unit) ⨿ (some: T);
const sky := Color::blue();
const found: Option(U24) := Option::some(5);
const missing: Option(U24) := Option(U24)::none();

# The cases of a sum without names are chosen by position.
const Either := U24 ⨿ Bool;
const number := Either::0(5);
const flag := Either::1(true);

# `match` joins closures into a function that calls the first whose pattern fits.
const or_zero: Option(U24) -> U24 := match {
    Option::none() => 0,
    Option::some(n) => n,
};
const describe: I13 -> U3 := match {
    -1 => 1,
    0 => 2,
    # A name fits anything, and so does `_`.
    _ => 3,
};
const both: Option(U24) × Option(U24) -> U24 := match {
    (Option::some(a), Option::some(b)) => a + b,
    (a, b) => or_zero(a) + or_zero(b),
};
const matched: U24 := match { 0 => 1, _ => 0 }(5);

const pass_action: IO(U24) -> (IO(U24) -> IO(Unit)) ~> IO(Unit) := action => next => next(action);

# `()` is an ordinary argument, passed by `answer()`.
const answer: Unit -> U24 := () => 42;
const ignored_parameter: U24 -> U24 -> U24 := _ => y => y;

# Declarations can be in any order.
const forward: U24 -> U24 := x => later(x);
const later := (x: U24) => x + 1;

# Inside a constant, types can come from the body of a closure or from later uses.
const locals: U24 -> U24 := x => {
    let identity := value => value;
    let inferred := identity(x);
    let typed: U24 -> U24 := value => value + 1;
    let captured := (value: U24) => value + inferred;
    typed(captured(x))
};

# Blocks can name types, hide outer names, and contain other blocks.
const blocks: U24 -> U24 := x => {
    let Word := U24;
    let x: Word := x + 1;
    let nested := {
        let Word := U3;
        let small: Word := 1;
        let _ := small;
        x + 1
    };
    let argument := apply(value => value + 1)({ x });
    let operated := { x } + 1;
    let called := { increment }(x);
    let immediate := ((value: U24) => value + 1)(x);

    # Nothing uses the value of a block in the middle.
    { nested }
    let _ := argument;
    { operated };
    ;;
    let _ := called;
    let _ := immediate;

    # The block at the end gives the outer one its value.
    { nested + argument }
};

# IO actions are values. This names one without running it.
const read_again: IO(U24) := read_number;

# An action block combines steps into one action. `<-` names a step's result.
const read_sum: Text -> IO(U24) := prompt => @{
    print(prompt);
    let a <- read_number;
    let b: U24 <- read_number;
    let _ <- read_again;
    # := only names a value, so this doesn't run anything.
    let total := a + b;
    ret total;
};

# The last action gives the block's result.
const read_after: Text -> IO(U24) := prompt => @{ print(prompt); read_number };

# Each block that runs steps has its own marker. A return ends only that block.
const countdown: U24 -> IO(Unit) := n => @{
    if n > 0 then @{ show(n); countdown(n - 1); }
    @{ print_blank; } if n > 0 else @{ ret; }
    # A block without `@` is pure, even in here.
    let doubled := { let copy := n; copy + n };
    show(doubled)
};

# Action blocks work for any type with an instance of `Monad`, not only IO.
class Monad: ($ -> $) -> $ := M =>
    (pure: ∀A. A -> M(A))
    × ((>>=): ∀A. ∀B. M(A) -> (A ~> M(B)) ~> M(B));
instance Monad(Option) := (
    pure := x => Option::some(x),
    (>>=) := maybe => next => match {
        Option::none() => Option::none(),
        Option::some(x) => next(x),
    }(maybe),
);
# A step that is `none` ends the block with `none`.
const add_both: Option(U24) -> Option(U24) -> Option(U24) := a => b => @{
    let x <- a;
    let y <- b;
    ret x + y;
};
# Running an action uses it up, so this takes a function that makes one each time.
const run_twice: ∀M where M is Monad. (Unit -> M(Unit)) -> M(Unit) := make => @{ make(); make() };

# Running a program runs `main`.
const main: IO(Unit) := @{
    let n <- read_sum("Two numbers?");
    countdown(n)
};

# Conditions and branches can be any expression, with or without braces.
const max: U24 -> U24 -> U24 := a => b => if a > b then a else b;
const compare: U24 -> U24 -> U3 := a => b =>
    if a == b then 0 else if a < b then 1 else 2;
const conditionals: U24 -> U24 := x => {
    # The parser accepts these without else, but the type checker only does in `@{ }`.
    if x == 0 then { sink(1); }
    if x == 1 then { sink(2); } else { sink(x); }

    # The addition belongs to the else branch unless the conditional is grouped.
    let in_else := if x > 9 then { x } else { 0 } + 1;
    let whole := (if x > 9 then { x } else { 0 }) + 1;
    in_else + whole
};

# The trailing form binds more loosely than operators; else is optional here too.
const trailing: U24 -> U24 := x => {
    sink(x) if x > 9;
    { sink(x); } if x > 5 else { sink(0); }
    # This if has a then, so it starts a new statement after the brace.
    if x == 0 then { sink(1); }
    x + 1 if x < 9 else 0
};

# `()` is the only value of type Unit.
const sink: U24 -> Unit := _ => {};
const explicit_unit: Unit -> Unit := () => ();
const discard: U24 -> U24 := x => {
    let empty := {};
    let ended := { let _ := x; };
    let sink := (_: U24) => {};
    sink(x);
    let _ := empty;
    let _ := ended;
    x
};

# Precedence, and chains of comparisons.
const bitwise: U24 -> U24 -> U24 -> U24 := a => b => c => a | b ^ c & a;
const power: Unit -> I24 := () => -2 ** 2;
const ordered: U24 -> U24 -> U24 -> Bool := a => b => c => a < b <= c;
const equal: U24 -> U24 -> U24 -> Bool := a => b => c => a == b == c;

# The right side of `&&` and `||` can rely on what the left side showed.
const fits: U24 -> U24 -> Bool := n => size => n != 0 && size / n > 1;
const outside: U24 -> Bool := n => n < 10 || n > 20;

# `>>=` passes the result of an action to a function that returns the next action.
const read_then_show: IO(Unit) := read_number >>= show;

# These aren't keywords.
const fn: U24 -> U24 := x => x;
const fun: U24 -> U24 := x => x;
```

## Mistakes

```ogre
# Nothing decides the type of x, which the type checker reports.
const unknown := x => x;

# A closure takes one pattern, and only patterns can contain `_` or a type.
const two_parameters: U24 -> U24 -> U24 := |x, y| x + y;
const not_a_pattern: U24 -> U24 := x + 1 => x;
const no_value: U24 := _;

# The value is passed to a `match`, and its closures are separated by commas.
const value_first: U24 -> U24 := x => match x { 0 => 1, n => n };
const semicolons: U24 -> U24 := match { 0 => 1; n => n; };

# Types use `×`, not commas: `(a: U24) × (b: U24)`.
const named_pair: (a: U24, b: U24) -> U24 := (a, b) => a + b;

# A class is declared by its name, and an instance applies it to a type.
class Wrong(T) := (zero: T);
instance Num := (zero := 0);

# `type` only declares types, whose names start uppercase.
type word := U24;
type $Kind := $;

# A constant needs a value, and there is no special syntax for functions.
const missing: U24 -> U24;
fun old_definition(x: U24) -> U24 { x }

# The parenthesis of a call touches the function, and `(x,)` isn't a tuple.
const separated_call: U24 := increment (7);
const one_element: U24 := (7,);

# This holds for types as well.
const separated: IO (U24) := action;

# These belong directly inside an action block. The inner block here is unmarked.
const bind_outside: U24 := { let x <- read_number; x };
const return_outside: U24 -> U24 := x => { ret x; };
const inner_block: IO(Unit) := @{ { let x <- read_number; } };

# A marker needs a block, and a single action needs no marker.
const marked_call: IO(Unit) := @print(text);

# The type checker rejects this result.
const wrong: Unit -> U24 := () => (x: U24) => x;

# Constants can't depend on their own value.
const cycle_a: U24 := cycle_b;
const cycle_b: U24 := cycle_a;
```

`items[i]` is parsed, but nothing can be indexed yet.
