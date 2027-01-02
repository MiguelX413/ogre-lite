# Type checking

The `checker` crate works out the type of every expression in a file. `check` takes a
`ParsedFile` and its `Resolution`, and returns a `Checked`:

- `type_of` gives the type of a declaration.
- `name` gives the type of a name where it is introduced, and of what follows `.` or `::`. For
  the latter it also says which part, case or `type` in the file that is.
- `diagnostics` lists the mistakes.

The [semantics](semantics.md) say what each form means.

`problems` joins the diagnostics with those for syntax and names, and `ogre check` prints them:

```console
$ ogre check
a.ogre:1:16: error: this number doesn't fit in `U8`
a.ogre:4:23: warning: the types here aren't checked yet
```

It fails if there is an error, but not if there are only warnings. Paths work as in
`ogre fmt`, so `ogre check -` reads standard input.

### Warnings

`--lint name=level` turns a kind of warning `off`, or makes it a `warning` or an `error`. It can be
given several times:

```sh
ogre check --lint unused-name=off --lint not-checked=error
```

| Name | Warns about |
| --- | --- |
| `statement-after-return` | Statements after `ret`, which never run |
| `unused-name` | A `let` name or an argument that nothing uses, unless it starts with `_` |
| `not-checked` | Something that [isn't checked yet](#not-checked-yet) |
| `discarded-value` | A value that a statement computes and nothing uses |
| `dropped-result` | A step in `@{ }` whose result nothing uses |
| `unreachable-closure` | A closure in a `match` whose values earlier ones cover |
| `trusted-condition` | The condition of a `trust`. This is off unless it's turned on |

## Types are values

A type is a value that exists only at compile time, and it has a type itself: `U24` has type
`$`, and `$ -> $` has type `$$`. To check a type such as `Endo(U24)`, the checker runs `Endo`.
It gives up after a fixed number of steps, which is an error.

- `const` only names a type, so two names for one type are interchangeable.
- `type` makes a new type, equal only to itself with equal arguments.
- Products and sums are equal when their parts have the same names and types in the same
  order.
- A type can only contain itself inside a `Box`, which stores a value in memory of its own. Without
  one, each value would have another one inside it, and no size would be enough. Functions and
  actions need no `Box`, since they are always stored that way.

  ```ogre
  type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
  const sum: List(U8) -> U8 := match {
      List::empty() => 0,
      List::more(n, Box::new(rest)) => n + sum(rest),
  };
  ```
- `U24` is `U(24)`. A width can be any computed `Nat`. The only value of `U0` and
  `I0` is 0, and a width that isn't known could be 0, so not every `U(n)` has a 1.

## Working out types

- A constant's type comes from its own definition, never from the places that use it.
- A constant can only leave out its type if the assigned value makes it clear. A number that
  could have several types must state one, and so must a parameter whose type only shows in
  the body of the function:

  ```ogre
  const five := add(2)(3);                    # `add` gives a `U24`
  const limit: U24 := 5;                      # `const limit := 5;` is an error
  const increment := (x: U24) => add(x)(1);   # and so is `x => add(x)(1)`
  ```

- Within one constant, any use can decide the type of a name.
- A number takes its type from its surroundings and must fit in it. If nothing decides, a
  number inside a constant is an `Int`.
- If the width isn't known, a number needs a [proof](#proofs) that it fits:

  ```ogre
  const increase: ∀(n: Nat) where n > 0. U(n) -> U(n) := x => x + 1;
  const one_or_zero: (n: Nat) -> U(n) := n => if n > 0 then 1 else 0;
  const wrong: ∀(n: Nat). U(n) -> U(n) := x => x + 1;    # error: `U0` has no 1
  ```
- Any other type that nothing decides must be stated, as in `const same := x => x;`. Nothing
  is made generic automatically.
- A constant's value can't depend on itself, as in `const a: U24 := b; const b: U24 := a;`.
  Using it in the body of a function is fine, and so is using it after the first step of an
  `@{ }`.
- A constant that refers to itself, even through another one, states its type. A `type`
  without a stated kind has kind `$`.

Names of values are `snake_case`, names of types `TitleCase`, and names of kinds start with
`$`. A function is written like what it finally returns.

After an error the type is unknown. An unknown type fits everything, so the same mistake isn't
reported again further on.

## Operators, conditionals and blocks

- Both operands of an operator have the same type, and so has the result. Comparisons give a
  `Bool`. `!`, `&&` and `||` take `Bool`s.
- Integers and `Int` have every operator. Other types get theirs from
  [classes](#classes-and-instances).
- `-n` needs a signed type. `-1` can't be a `U24`, although `0 - 1` wraps. `-128` is an `I8`, but
  `-(128)` is an error, since `128` isn't one.
- `<<` and `>>` also take a distance of the same type. Bits that leave the type are lost, so
  a distance of its width or more gives 0, or -1 for `>>` on a negative number.
- Both branches of an `if` have the same type. Outside `@{ }` it needs an `else`.
- A block has the type of the expression at its end, or `Unit` without one. A statement
  such as `f(x);` in a plain block does nothing, which is the warning `discarded-value`, unless
  the type of `f(x)` [promises something](#proofs).

The compiler computes these with the same wrapping as at run time. It doesn't compute numbers
with more than 100,000 bits.

## Conversions and safety

Integers of different types only mix after a conversion:

```ogre
const widen := (n: U8) => U24::from(n);
const low_byte := (n: U24) => U8::wrapping_from(n);
const try_byte := (n: U24) => U8::checked_from(n);    # an `Option(U8)`
```

- `from` needs a proof that the number fits. There is nothing to prove if the new type has
  every number of the old one. If a width isn't known, comparing the widths can be the proof:

  ```ogre
  const widen: (n: Nat) -> U(n) -> U(n + 1) := n => x => U(n + 1)::from(x);
  const shrink: (n: Nat) where n <= 8 -> U(n) -> U8 := _ => x => U8::from(x);
  ```
- `wrapping_from` keeps the lowest bits. `Int` and `Nat` don't have it, since they have no width.
- `checked_from` gives `none` if the number doesn't fit.
- The result also has to meet the conditions of its type, so `Nat::from(n)` needs a proof that `n`
  isn't negative, and `Nat::checked_from(n)` gives `none` if it is.

The right side of `/` and `%` needs a proof that it isn't zero. `/` rounds toward zero, so
`-7 / 2` is -3, and `%` gives what is left, so `-7 % 2` is -1.

`(/)`, `(%)` and `U8::from` are functions too. They mean the same as `a => b => a / b` and
`n => U8::from(n)`, so the type that they are used as must leave out the arguments that don't work:

```ogre
const NonZero := (d: U8) where d != 0;
const divide: U8 -> NonZero -> U8 := (/);
const share: NonZero -> U8 := (/)(100);
const shorten: (n: U24) where n < 200 -> U8 := U8::from;
const wrong: U8 -> U8 -> U8 := (/);    # error: this could divide by zero
```

## Proofs

Whatever needs a proof must have one, or it's an error. Nothing is checked at run time. A proof
can use the type of a number, and the conditions that are known to hold where it is needed:

```ogre
const divide_or_zero := (a: U24) => (b: U24) => if b != 0 then a / b else 0;
const is_small := (a: U24) => (b: U24) => b != 0 && a / b < 10;
const third := (n: U24) => {
    claim n / 3 <= n;
    n / 3
};
```

- An argument of type `(n: U24) where n != 0` isn't 0, and neither is the result of a function
  with that type.
- The branches of an `if` know what its condition was. The right side of `&&` knows that the left
  one is true, and that of `||` that it's false. The patterns of a `match` say nothing.
- `claim condition;` must be proven too. The rest of its block can use it.
- `trust condition;` is for what the compiler can't prove. It's believed, unless it can be proven
  false. The [warning](#warnings) `trusted-condition` finds every one:

  ```ogre
  const ratio := (a: Int) => (b: (b: Int) where b > 0) => {
      trust b * b > 0;
      a / (Int::clone(&b) * b)
  };
  ```
- After `f(x);` or `let y := f(x);`, the rest of the block can use what the type of `f(x)` promises:

  ```ogre
  const divide: (f: U8 -> U8) -> (positive: (x: U8) -> Unit where f(x) > 0) ~> U8 -> U8 :=
      f => positive => x => {
          positive(x);
          100 / f(x)
      };
  ```
- The compiler understands comparisons, `!`, `&&`, `||`, `if`, `+`, `-`, `~`, conversions,
  multiplying by a constant, and dividing by a positive constant, all with the wrapping that
  happens at run time. So `n + 1 > n` can be proven for an `Int` but not for a `U8`.
- Of anything else, such as `a * b` or `f(x)`, it only knows the type and that the same expression
  has the same value each time. An operator on `Int`s that aren't negative also never gives a
  negative result, except for `-`.
- It looks inside functions, so `if is_nonzero(n) then 1 / n else 0` works. A function that calls
  itself is only followed for a few calls.
- A proof that takes too much work counts as missing. Stating a step in between with `claim` can
  help.

### What only the compiler runs must end

A function that returns something like `Unit where a == b` is a proof. Proofs only matter to the
compiler, and aren't part of the finished program.

```ogre
type Nats := (zero: Unit) ⨿ (next: Box(Nats));
instance Eq(Nats);
const plus: Nats -> Nats ~> Nats := match {
    Nats::zero() => b => b,
    Nats::next(Box::new(a)) => b => Nats::next(Box::new(plus(a)(b))),
};
const plus_zero: (a: Nats) -> Unit where plus(a)(Nats::zero()) == a := match {
    Nats::zero() => (),
    Nats::next(Box::new(a)) => { plus_zero(a); },
};
```

A proof that goes on forever could promise anything, so each one must be sure to end. The same goes
for the conditions of `claim`, `trust` and `where`, for types, and for functions that a condition
gets as an argument. Every function that these use must be sure to end as well:

- Each time such a function calls itself, one of its arguments must get smaller, and always the same
  one. That can be a part that a pattern takes out of the argument, like `a` above, or a number that
  is proven to be smaller and not negative.
- Two functions that call each other can't be used there.
- Neither can a function that is an argument of an ordinary function, if nobody knows whether it
  ends and its type promises something, as in `U8 -> (n: U8) where n > 9`.
- A type such as `type Loop := (run: Loop -> U8);`, with a function that takes the type itself,
  can't be used in a proof or condition either.

No compiler can tell for every function whether it ends. This one only accepts what the rules above
show, so it also refuses some functions that do end.

Code that runs can still use all of them, since nothing after a call that goes on forever is
reached. To use the result in a claim, compute it first:

```ogre
const steps: Nat -> Int := n =>
    if n <= 1 then 0
    else if Int::clone(&n) % 2 == 0 then 1 + steps(n / 2)
    else 1 + steps(3 * n + 1);
const shown: Nat -> Int := n => {
    let count := steps(n);    # `claim steps(n) == steps(n);` would be an error
    claim count - count == 0;
    count
};
```

## Constraints

```ogre
const NonZero := (n: U24) where n != 0;
const at_least_one: U24 -> NonZero := n => if n == 0 then 1 else n;
const hundredth: U24 -> U24 := n => 100 / at_least_one(n);
```

- A value needs a proof wherever a type with a condition is expected. This includes the result of
  a function, whose callers can then rely on it.
- For everything else, the value has the type under the condition. If `n` is a `NonZero`, then
  `n - 1` is a `U24`, and `let m := n;` keeps the condition.
- Two such types are equal if each condition can be proven from the other.
- Inside another type, nothing is converted by itself. `Option::some(5)` can be an
  `Option(NonZero)`, but an `Option(NonZero)` isn't an `Option(U24)`, and a `NonZero -> U24` isn't
  a `U24 -> U24`.
- An `A -> B` can be used as an `A ~> B`, but not the other way around. This also works for the
  arguments and results of functions: a `U8 -> U8 -> U8` can be a `U8 ~> U8 ~> U8`, and a
  `(U8 ~> U8) -> U8` can be a `(U8 -> U8) -> U8`.
- The arrow of a closure without a stated type depends on how it is used, so
  `Option::some(x => x)` can be an `Option(U8 ~> U8)`. If nothing decides it, it is `~>` for a
  closure that [can only be called once](semantics.md#giving-values-away), and `->` for others.
- `(+)` is an `Int -> Int ~> Int` but a `U8 -> U8 -> U8`, since it takes its sides like any
  function.

## Products, sums and new types

- `(x := 1, y := 2)` is a product with those names, in that order. It isn't a `U24 × U24`,
  and `(1, 2)` isn't a `(x: U24) × (y: U24)`.
- `.` needs a base whose type is already known at that point, so `p => p.x` must state the
  type of `p`. It looks through any number of `type`s.
- `Type::new` takes what the `type` contains, and `Type::name` what the case contains. The
  arguments of the type can be left out: `Option::some(5)` works them out.
- A pattern has the type of the value that it looks like, and gives its names the types of
  the parts they stand for.

## Coverage

The patterns of a `match` must cover every value of its parameter, and so must the single
pattern of a closure or a `let`. The error names a value that is missing:

```ogre
const f: Option(U8) -> U8 := match {    # error: nothing covers `Option::none()`
    Option::some(n) => n,
};
```

- Numbers can be covered by listing all of them, so `0` and `1` cover a `Bool`. They also cover a
  `U(n)` where `n` is known to be 1.
- Values that the condition of a type rules out can be left out, so `1` covers
  `(n: U1) where n != 0`. A closure for such a value is never called. If the compiler can't prove
  that a value is impossible, it must be covered.
- Closures run in order, so one whose values are all covered by earlier ones is never called.
  This is the warning `unreachable-closure`.
- The search for missing values has a limit, and reaching it is an error. Very long lists of
  patterns may also skip the warning.

## Types that depend on an argument

A name before `->` can be used after it:

```ogre
const zero_of: (n: Nat) -> U(n) := _ => 0;
const three_bits: U3 := zero_of(3);
const subtract: (a: U24) -> (b: U24) where b <= a -> U24 := a => b => a - b;
```

- The type of a call follows from its argument, so `zero_of(2 + 3)` is a `U5`.
- Anything in a type except for a condition must be known when compiling. The argument of a function
  counts as known if its stated type says that the result depends on it, or if the function makes a
  type. Every call must then give it a value that is known as well:

  ```ogre
  const f: (n: Nat) -> U(n) := n => zero_of(n);
  const g: Nat -> U8 := n => { let a := zero_of(n); 0 };    # error: `n` is only known at run time
  ```

- Conditions can use any argument, so `a` and `b` in `subtract(a)(b)` can be known only at run time.
- Two widths such as `n + 1` and `1 + n` are equal if there is a [proof](#proofs) that they are.
- `(n: Nat) -> U(n)` can't be used as a `Nat -> U8`, or the other way around.

The later parts of a product can use earlier ones in the same way:

```ogre
type Sized := (n: Nat) × (value: U(n));
const seven: Sized := Sized::new((n := 3, value := 7));    # `seven.value` is a `U3`
type Range := (low: U8) × (high: (high: U8) where high >= low);
```

- The `n` of every `Sized` must be known when compiling, although its `value` can be known only at
  run time. An `IO(Sized)` can't be used, since nothing is known about the result of an action.
- A function that takes a `Sized` can use its `n` in types, just like a `(n: Nat) -> U(n) -> A` can.
  Every call must then know it.
- `low` and `high` can both be known only at run time, since only a condition uses them.

## Generics

- Using a value of type `∀T. T -> T` leaves `T` open, and the use decides it. This also works
  for values, such as the `n` in `∀(n: Nat). U(n) -> U(n)`, and for type functions, such as the
  `M` in `∀M. (U8 -> M(U8)) -> M(U8)`. The kind of `M` follows from the rest of the type.
- The definition is checked once, for a `T` that is only equal to itself. So `x => 1` isn't a
  `∀T. T -> T`.
- An argument can be generic if its type is stated: `(f: ∀T. T -> T) => (f(5), f(()))`.
- The type after `∀T where T is Ord.` can use the operations of `Ord` too, as in
  `(a: T) -> (b: T) -> (m: T) where b <= m`.
- A condition about classes can only ask for them, alone or with `&&`. `∀T where !(T is Eq).` and
  `∀T where T is Eq || T is Num.` are errors, so a new instance never makes a use wrong. The same
  goes for classes and instances.
- `∀` can also have conditions on values, which every use must meet and the function can rely on:

  ```ogre
  const share: ∀(n: Nat) where n != 0. U(n) -> Nat := _ => 100 / n;
  const a: Nat := share(U8::from(1));    # `n` is 8
  const gap: ∀(n: Nat). ∀(m: Nat) where m < n. U(n) -> U(m) -> Nat := _ => _ => n - m;
  ```

  The name needs a type there, so `∀n where n != 0.` is an error. `∀(n: Wide).` means the same as
  `∀(n: Nat) where n > 4.` if `Wide` is `(n: Nat) where n > 4`.
- Something must be able to decide `T`. `∀T. U8` is an error, and so is
  `const same := identity;`, which has to state a type, generic or not.
- Two `∀` types are equal when only their names differ.
- Generic code treats all values of `T` alike, so `T` can't be a type whose values have different
  sizes, such as `(n: Nat) × U(n)`. A function can still take such a value, or an `Option` of it, if
  its type says so.

Inside a generic function, proofs know nothing about `a + b` on a width that isn't known, not even
about `1 + 1`, which is 0 in a `U1`. A call with a known width can be computed.

### Types that grow

The compiler makes a copy of a function for each type that it is used with. So a function can't call
itself with a larger type each time, not even through other functions:

```ogre
const f: ∀T. T -> Int ~> Int := x => n =>
    if n == 0 then 0 else f((x, 1))(n - 1);    # error: `T`, `T × U8`, `(T × U8) × U8`, …
```

- It's an error even if the calls would end, since the compiler can't know when.
- Calling itself with the same type, a part of it, or one that has nothing to do with `T` is fine.
- This doesn't find growing numbers, as in a call with `U(n + 1)`, or growth that depends on which
  instance a caller chooses. It also doesn't find a `type` that contains ever larger versions of
  itself, such as a `Nest(T)` with a `Box(Nest(T × T))` in it.

## Classes and instances

```ogre
class Empty: $ -> $ := T => (empty: T);
class Sum: (T: $) where T is Empty -> $ := T => (add: T -> T ~> T);

instance Empty(U8) := (empty := 0);
instance ∀A where A is Empty. ∀B where B is Empty. Empty(A × B) := (
    empty := (A::empty, B::empty),
);
```

- A class states its kind and gives a product whose parts all have names. After `where`, its
  kind can require other classes, but not in a circle. Here every type with `Sum` must also
  have `Empty`.
- An instance defines exactly the operations of its class, in the same order, but can leave out
  those with a [default](#defaults). One with `∀` covers every type that fits its head and meets its
  conditions.
- Two instances of a class whose heads could fit the same type are an error, whatever their
  conditions are.
- `T is Sum` holds if some instance covers `T`, or if a condition around it says so. Where that
  is needed but can't be shown, it's an error. It never decides a type that is still open.
- `T::empty` looks through the classes that `T` has. `Empty(T)::empty` names the class, which is
  necessary if several of them have an `empty`. `Option::map` finds operations of `Option` itself.
- `instance Eq(Meters);` needs `Meters` to be a `type` whose contents have an instance of `Eq`.
  The classes that `Eq` requires are needed as well, as for any instance.

A class can have laws, which are parts that [promise something](#proofs) about the others. An
instance proves a law by defining it:

```ogre
class Same: $ -> $ := T =>
    (same: &T -> &T -> Bool)
    × (reflexive: (x: &T) -> Unit where T::same(x)(x));

type Parity := Int;
instance Same(Parity) := (
    same := match {
        Parity::new(a) => match { Parity::new(b) => Int::clone(a) % 2 == Int::clone(b) % 2 },
    },
    reflexive := _ => (),
);

const compare: ∀T where T is Same. T -> Bool := x => {
    T::reflexive(&x);
    claim T::same(&x)(&x);
    T::same(&x)(&x)
};
```

- Inside a class, its operations already work on `T`, so a class with `(==)` can say `x == x`. The
  names of earlier parts work too, as in `same(x)(x)`.
- If the compiler can't find the proof by itself, the definition can help with `claim` and with
  other proofs, such as the laws of a type inside this one.
- If a class has laws and requires another class, `instance Ord(Meters);` needs
  `instance Eq(Meters);` too, and not an instance of its own, since the laws can be about both.

### Defaults

A class can have a default for any part, including laws:

```ogre
class Measure: $ -> $ := T =>
    (size: T -> Nat)
    × (is_empty: T -> Bool := x => size(x) == 0)
    × (consistent: (x: T) where T::is_empty(x) -> Unit where T::size(x) == 0 := _ => ());

instance Measure(U8) := (size := _ => 1);
```

- A default can use the names of earlier parts, and every part as `T::size`. If an instance defines
  such a part, the default uses that definition.
- The types in a default are checked once, in the class. What has to be proven about it, such as
  `consistent` above, is checked for every instance that uses it. An instance for which that fails
  must define the part itself.

### Operators

An operator on something other than an integer looks for a class with that operator among those
that the type has:

- `+` uses the class with `(+)`, `==` and `!=` the one with `(==)`, and `<`, `<=`, `>` and `>=`
  the one with `(<=)`. If the type has several, it's an error.
- In a class for `T`, `(==)` and `(<=)` have the type `&T -> &T -> Bool`, and other operators
  `T -> T ~> T` or `T -> T -> T`. `a == b` borrows both sides by itself. A class can't have
  `(!=)`, `(<)`, `(>)`, `(>=)`, `(&&)` or `(||)`.
- The sides of `/` and `%` can have conditions in the class. `a / b` then needs a proof of them,
  like a call. In the standard file, `Div` has such a condition, and its instances include all
  integers:

  ```ogre
  const ratio: ∀T where T is Div. T -> (b: T) where b != T::zero ~> T := a => b => a / b;
  const rest: ∀T where T is Div. T -> T ~> Option(T) :=
      a => b => if b == T::zero then Option::none() else Option::some(a % b);
  ```

- Numbers always use the operators of the compiler. A type with conditions, such as `Nat`, has the
  instances of the type under them.
- `-x`, `+x` and `~x` only work on numbers.
- The compiler supplies `Eq`, `Ord`, `Clone` and `Copy` for products and sums whose parts all have
  them, so `instance Eq(U8 × U8)` is an error. `type Point := U8 × U8;` still needs
  `instance Eq(Point);`.
- `(n: Nat) × U(n)` has `Eq` and `Ord` too, because every `U(n)` does. Its second parts are only
  compared if the first ones are equal, and then both are of the same type.

The compiler can compute the operations of every instance, so types and conditions can use them:

```ogre
const twice: ∀T where T is Add && T is Copy. T -> T := x => x + x;
const size: U8 := 200;
const small: U(if twice(size) == 144 then 3 else 9) := 7;    # a `U3`
```

- What each `∀` name stands for is known in every call, so `+` and `T::zero` use the right instance.
- Proofs know that products are equal if all their parts are, and sums if they have the same case
  with equal contents. After `if p != (0, 0)`, `p.0` and `p.1` can't both be 0.
- Nothing is known about `==` for a `T` that is only an argument, not even that `x == x`, until the
  code uses one of its [laws](#the-laws-of-eq-and-ord).

### The laws of `Eq` and `Ord`

| Law | What it promises |
| --- | --- |
| `Eq(T)::reflexive(x)` | `x == x` |
| `Eq(T)::symmetric(x)(y)` | `y == x`, if `x == y` |
| `Eq(T)::transitive(x)(y)(z)` | `x == z`, if `x == y` and `y == z` |
| `Ord(T)::total(x)(y)` | `x <= y \|\| y <= x` |
| `Ord(T)::transitive(x)(y)(z)` | `x <= z`, if `x <= y` and `y <= z` |
| `Ord(T)::antisymmetric(x)(y)` | `(x == y) == (x <= y && y <= x)` |

They all have defaults, so an instance only has to prove what the compiler can't:

```ogre
type Modulo := Int;
instance Eq(Modulo) := (
    (==) := Modulo::new(a) => Modulo::new(b) => Int::clone(a) % 7 == Int::clone(b) % 7
);

type Holder: $ -> $ := T => (value: T);
instance ∀T where T is Eq. Eq(Holder(T)) := (
    (==) := a => b => a.value == b.value,
    reflexive := x => T::reflexive(x.value),
    symmetric := x => y => T::symmetric(x.value)(y.value),
    transitive := x => y => z => T::transitive(x.value)(y.value)(z.value),
);
```

- Equal values can still be different in other ways, such as `Modulo::new(1)` and `Modulo::new(8)`.
  So `f(a) == f(b)` doesn't follow from `a == b`.
- The laws hold for products and sums too, and for an instance without a value, such as
  `instance ∀T where T is Eq. Eq(Holder(T));`.
- The laws only look at their arguments, so they take borrowed ones: `T::reflexive(&x);`.
- Both classes have a `transitive`, so a type with an order needs `Eq(T)::transitive` or
  `Ord(T)::transitive`.

## Actions

- The steps of an `@{ }` are actions that share one type function, such as `IO`, which needs an
  instance of the standard `Monad`. The expected type or the first step decides which it is.
  If nothing does, as in `const a := @{ ret (); };`, the type must be stated.
- In `let x <- a;`, `x` has the type of the result of `a`. The pattern must cover every result.
- `ret x;` gives the block's result. Code after it can have any type, since it never runs.
- A step without `<-` whose result isn't `Unit` gets the warning `dropped-result`:

  ```ogre
  const pause: IO(Unit) := @{
      read_line;             # warning: nothing uses the result of this step
      let _ <- read_line;    # no warning
  };
  ```

- `a >>= f` is checked in the same way, and `(>>=)` works for every type with a `Monad`.

The compiler never runs actions, so their results can't be used in types.

## Lifetimes

- Two types are equal even if their lifetimes aren't, so `&T` always fits `Ref(a)(T)`. Comparing the
  types only tells the checker that what one of them borrows, the other can borrow too.
- Once every type is known, the checker follows these links from each value back to the `&x` that
  it can come from. It reports the value if `x` is gone by then.
- A function has to work for any lifetime of its arguments. Its result can only have the lifetime
  that the type says, whatever the function is called with.
- A constant that is a function can't leave out its type if it returns something borrowed.
- Within one function, a closure without a stated type has the same lifetimes in every call. If one
  of its results is still used, all the values that it was called with must still be there.

## Unsafe and foreign functions

- A call of an `unsafe A -> B` outside `unsafe { }` is an error, whatever it is called through: a
  name, a part of a value, or an operation of a class.
- `unsafe` is part of the type, so passing `c_putchar` to `>>=` is an error even in `unsafe { }`. A
  closure there can call it: `a >>= (c => c_putchar(c))`.
- The type of `foreign("name")` must be stated where it is used, as that of a constant or a `let`.
  Whether C has such a function, and with that type, isn't checked.
- The compiler never runs foreign functions. Proofs only know that one gives the same result for the
  same arguments, and types can't use the result.

## Not checked yet

- Numbers with a fraction, strings and characters.
- What `clone` gives for a product or sum, if an instance of `Clone` in one of its parts was written
  by hand and a type or a proof needs it.
- Computed numbers with more than 100,000 bits, where a type or a proof needs them.
- Some widths that come from a class: the `U(T::size)` that a function returns, if the type of an
  argument decides `T` too late, and the one of a part that an instance defines. In a class,
  `U(size)` works.

A declaration that uses one of these gets the warning `not-checked` at the first such place. The
rest of it is still checked, unless its stated type is what isn't supported.
