# Ogre Lite semantics

What each form means, what type it has, and when two are equal. [Type
checking](type-checking.md) lists what the compiler checks so far.

## Names

- `const` and `let` name a value, a type or a function. The name and what it stands for
  are interchangeable.
- A `const` states its type unless the value makes it clear. Nothing is guessed: `5` could be
  a `U8` or a `U24`, and `x => x + 1` could take either.
- The value of a `const` can't depend on itself.
- `type` makes a new type, different from every other.
- `(x: A)` names a value of type `A`. Whatever follows can use the name.
- A name defined at the top of a file is visible in the whole file. A `let` name is visible
  after its definition, and can hide an earlier name.
- The names in a leading `∀T.` are also visible in the value of the binding.
- The [standard file](../resolver/src/prelude.ogre) defines `Bool`, `true`, `false`, `Option`,
  `Box`, `Pointer`, `Step`, `loop`, `forever`, and classes such as `Num` and `Monad` for every
  program. A file's own definition hides the standard one, but syntax such as `if` and `@{ }` still
  uses the standard one.
- Two declarations in a file can't share a name, and neither can two parts of one pattern.
  `U24` and similar names can't be defined again.
- A `let` name or closure argument that nothing uses is a warning, unless it starts with
  `_`.
- Values are `snake_case`, types are `TitleCase`, and kinds start with `$`. A function
  is spelled like what it finally returns.

## Functions

- `A -> B` is the type of a function from `A` to `B`, and `x => body` makes one. A
  function takes one argument.
- `A ~> B` is the type of a function that can only be called once. One that can be called any number
  of times, an `A -> B`, also works where an `A ~> B` is expected.
- `f(a)` calls `f`. If `f` has type `(a: A) -> B`, then `B` can mention `a`.
- `∀T. B` and `∀(n: A). B` also take an argument, but the compiler works it out instead
  of the caller passing it.
- An operator in parentheses is a function: `(+)(2)(3)` is `2 + 3`.
- `a && b` is short for `if a then b else false`, and `a || b` for
  `if a then true else b`. The right side can rely on what the left side showed.
  `&` and `|` combine bits.
- `a < b < c` is short for `a < b && b < c`, with `b` evaluated once.
- A function may never finish. If the compiler has to run one, for a type or a condition,
  and it takes too many steps, that is an error.

## Patterns

- The part before `=>`, or after `let`, is a pattern. A name fits anything and is always
  new, even if a constant such as `true` has it. `_` fits anything too, and a literal such
  as `0` fits only itself.
- `(a, b)` takes a product apart, and `Type::name(a)` takes apart what the same call makes.
- `match { p => a, q => b }` is a function that calls the first closure whose pattern fits.
- The patterns of a `match` must cover every value, and so must the single pattern of a
  closure, or of `let` with either `:=` or `<-`. Otherwise it's an error.
- A closure that can never be called, because earlier ones cover everything, is a warning.

## Arithmetic

- `+`, `-` and `*` wrap around when the result doesn't fit: adding 1 to the largest `U24`
  gives 0. This also happens inside conditions, so `a + b <= 100` can be true for large
  numbers.
- `/` and `%` have no answer for a divisor of zero, so it must be proven not to be zero.
- `/` rounds toward zero, and `%` has the sign of its left side: `-7 / 2` is -3 and `-7 % 2`
  is -1.
- `Int` has every whole number and never wraps. `Nat` is `(n: Int) where n >= 0`, so
  subtracting two of them gives an `Int`, which needs a proof to be used as a `Nat`.
- Integers of different types only mix after a conversion. `U8::from(n)` needs a proof that
  `n` fits, `U8::wrapping_from(n)` keeps the lowest bits, and `U8::checked_from(n)` gives an
  `Option(U8)`.

## Loops

- `loop(start)(step)` calls `step` with `start`. If that returns `Step::again(next)`, it calls
  `step` with `next`, and so on. `Step::done(result)` ends the loop with that result.

  ```ogre
  const sum_to: U24 -> U24 := n => loop((n, 0))(match {
      (0, total) => Step::done(total),
      (i, total) => Step::again((i - 1, total + i)),
  });
  ```
- A loop can go on for as long as it has to, while a function that calls itself can run out of
  memory for its calls.
- `loop` is an ordinary function, so nothing changes while it runs. Each round gets its values from
  the one before.
- Nothing shows that a loop ends, so proofs and conditions can't use one.

## Products

- `A × B` has a value of each type, written `(a, b)`.
- Every part has a position: `pair.0`. A part can also have a name, and then both work:
  `start.x` is `start.0`.
- Later parts can use the names of earlier ones.
- A product can have a single part if it's named: `(value: U24)`, made by `(value := 5)`.
  Without a name, `(U24)` and `(5)` are only grouping.
- Before `->`, `where`, or `=>`, and after `∀`, `(x: A)` names a value of type `A` and
  makes no product. `((x: A)) -> B` takes the product.
- Two products are equal when their parts have the same types and names in the same
  order. `(x: U24) × (y: U24)` is not `U24 × U24`.
- `Unit` is the product of no parts. Its value is `()`.

## Sums

- `A ⨿ B` has a value of one of the types.
- Each case is a function from its contents. A case is chosen by name,
  `Option::some(5)`, or by position if the sum has no names, `Either::0(5)`.
- Equality works as for products.

`×`, `⨿` and `,` each build one flat list of parts, and parentheses make one part.
`A × B × C` has three parts; `(A × B) × C` has two.

## New types

- `Type::new(value)` wraps a value, and as a pattern it unwraps one. Every `type` has
  `new`, so a case can't have that name.
- Parts and cases can be reached through the wrapper: `start.x`, `Option::some(5)`.

## Giving values away

- Passing, returning or naming a value gives it away. After that, it's an error to use it again. If
  only some branches of an `if` or `match` give it away, it's gone after all of them.
- Types with the class `Copy` are the exception: their values are copied instead. Numbers with a
  fixed size have it, and so does everything borrowed. An `Int`, a `Nat`, a function, an action and
  a `T` that could be anything don't.
- `p.x` can be given away by itself. The other parts of `p` can still be used, but not `p`.
- What only the compiler runs doesn't count: types, conditions, claims and proofs.
- A constant, a name after `∀`, and an argument that the type of the result depends on are known
  when compiling. They can be used any number of times.

```ogre
const wrong: Int -> Int := n => n + n;    # error: the left side takes `n`
const double: Int -> Int := n => Int::clone(&n) + n;
```

- A function takes what it uses from outside. Write `let r := &x;` and use `r` in the function if it
  should only look at `x`. A closure or `match` that is called right where it is written takes
  nothing.
- Calling an `A -> B` only looks at it, so a `&(A -> B)` can be called too. Calling an `A ~> B`
  gives it away.
- A function that gives away what it took from outside can only be called once. That goes for most
  functions with several arguments, unless the first ones can be copied:

  ```ogre
  const pair: ∀A. ∀B. A -> B ~> A × B := x => y => (x, y);
  const pair_often: ∀A where A is Copy. ∀B. A -> B -> A × B := x => y => (x, y);
  const compose: (U8 -> U8) -> (U8 -> U8) ~> U8 -> U8 := f => g => x => f(g(x));
  ```
- Running an action gives it away. To repeat one, pass a function that makes it. An `@{ }` takes
  what it uses from outside, unless it is a step of another one.

## Borrowing

- `&x` borrows `x`: whoever gets it can look at the value without taking it. Its type is `&T`, which
  isn't the same as `T`. So `length(&list)` calls a function of type `&List(T) -> Nat`.
- What is taken out of a borrowed value is borrowed as well. This goes for patterns, which are the
  same as for other values, and for `.name`:

  ```ogre
  type List: $ -> $ := T => (empty: Unit) ⨿ (more: T × Box(List(T)));
  const length: ∀T. &List(T) -> Int := match {
      List::empty() => 0,
      List::more(_, Box::new(rest)) => 1 + length(rest),    # `rest` is a `&List(T)`
  };
  ```
- Comparisons only look at their sides, while other operators take them. Either side can be
  borrowed: `a == b` works the same for a `T` and a `&T`.
- `*x` copies the value that `x` borrows. It needs the class `Copy`, which numbers with a fixed size
  have: if `n` is a `&U8`, then `*n + 1` is a `U8`.
- Other types can have `Clone`. `T::clone(&x)` makes a copy that can need more memory, such as that
  of a list or an `Int`.
- Products and sums have `Copy` and `Clone` if all their parts do. A `type` gets them with
  `instance Copy(Point);` and `instance Clone(Point);`. `Copy` needs `Clone`, and can't be written
  in another way.

### Lifetimes

- A borrowed value can't be used after the value behind it was given away, and can't leave the block
  or function that the value belongs to:

  ```ogre
  const wrong: Int -> Bool := n => { let r := &n; let m := n; m == r };    # error: `n` is gone
  ```
- `&T` leaves out how long it lasts. `Ref(a)(T)` is the same type with a name for that, where `a` is
  a `Lifetime`. Each `&` in an argument has a lifetime of its own, which the caller decides.
- A `&` in a result lasts as long as the one borrowed argument before it. If there are several, or
  none, it's an error to leave out the lifetime:

  ```ogre
  const same: &Int -> &Int := n => n;
  const longer: ∀(a: Lifetime). Ref(a)(Int) -> Ref(a)(Int) -> Ref(a)(Int) :=
      x => y => if x < y then y else x;
  ```
- A `type` with something borrowed in it takes the lifetime as an argument. A `View(a)(T)` can be
  used for as long as `a`:

  ```ogre
  type View: Lifetime -> $ -> $ := a => T => (of: Ref(a)(T)) × (size: U8);
  const look_at: ∀(a: Lifetime). ∀T. Ref(a)(T) -> View(a)(T) :=
      x => View::new((of := x, size := 1));
  ```
- The type of a function or an action doesn't say what it borrowed. If a call results in one, that
  counts as borrowing everything the call got. So with `f: &A -> B -> C`, `f(&x)` still borrows `x`.
- The steps of an `@{ }` for `IO` run one after the other, so `@{ show(&n); use(n) }` can give away
  `n` after the first one. Other actions can keep a step for later, so there `n` must last.
- Constants last forever: `&primes` can go anywhere. Values without a name, as in `&f(x)`, last
  until the end of the block or function around them.

### Freeing values

- A value is freed at the end of its block or function, unless it was given away. The newest one
  comes first. If only some branches of an `if` or `match` give it away, the others free it when
  they end.
- A `type` with an instance of `Drop` can do something right before that, such as closing a file.
  `drop` looks at the value and returns the action to run. After that, the parts of the value are
  freed.

  ```ogre
  const close_handle: U32 -> IO(Unit) := _ => IO::pure(());
  type File := (handle: U32) × (name: Int);
  instance Drop(File) := (
      drop := file => close_handle(*file.handle)
  );
  ```
- This also happens where pure code frees a value. `drop` runs by itself, so nobody can call it.
- A value whose type has `Drop` can't be taken apart, neither by a pattern nor by giving away
  `file.name`. Looking at its parts is fine, as in `&file.name`, and so is copying one.
- What such a value borrows must still be there when it is freed. That also goes for functions and
  actions that come from a call, since their types don't say what is in them.
- An instance of `Drop` is for all values of a `type`, so it can't have conditions. The type can't
  have `Copy` too.

## Foreign functions

- `foreign("name")` is a function written in C. Its type has to be stated, and the compiler believes
  it.
- `unsafe A -> B` is the type of a function that nobody has checked. Such a function can only be
  called in `unsafe { }`, by code that makes sure the call is fine. What the block gives is an
  ordinary value:

  ```ogre
  const c_putchar: unsafe CInt -> IO(CInt) := foreign("putchar");
  const put: CInt -> IO(CInt) := c => unsafe { c_putchar(c) };
  ```
- `unsafe` is about the next call: with `f: unsafe A -> B -> C`, only `f(a)` needs `unsafe { }`. An
  `A -> B` also works where an `unsafe A -> B` is expected, but not the other way around.
- `unsafe { }` is otherwise the same as `{ }`, and `unsafe @{ }` the same as `@{ }`. They allow
  nothing but these calls. The body of an unsafe function still needs its own.
- A type without `IO` promises that the function does nothing else, and always gives the same result
  for the same arguments. An `IO` action calls C each time it runs.
- C takes and returns types with the class `Foreign`: integers with 8, 16, 32 or 64 bits, `Unit`,
  and `Pointer(T)`. `CInt`, `CSize` and the like are names for the integers that C uses. Several
  arguments are one product, and `Unit` is no argument or no result.
- `instance Foreign(Type);` is for a `type` whose contents have `Foreign`. C gets or gives the
  contents. A value with `Drop` that is passed to C belongs to C after that, and one that C returns
  is freed like any other.
- An argument can also be a `&T`. C gets a pointer that is valid until the function returns, and can
  only read from it.
- Arguments can have conditions, which the caller has to prove. Results can't, since C proves
  nothing.

### Pointers

- A `Pointer(T)` is an address in memory, and nothing more. It can be copied freely, nobody knows
  whether there is a `T`, and nothing is freed with it. `Pointer::new(address := 0)` is C's `NULL`.
- `T::read(pointer)` and `T::write(pointer)(value)` use the memory there, for any `T` with
  `Foreign`. Both are unsafe. `T::offset(pointer)(n)` is the address of the value `n` places
  further, each of which takes `T::byte_size` bytes.
- Memory from C gets an owner by wrapping its pointer in a `type` with `Drop`:

  ```ogre
  const c_malloc: unsafe CSize -> IO(Buffer) := foreign("malloc");
  const c_free: unsafe Pointer(U8) -> IO(Unit) := foreign("free");

  type Buffer := (start: Pointer(U8));
  instance Foreign(Buffer);
  instance Drop(Buffer) := (
      drop := buffer => unsafe { c_free(*buffer.start) }
  );
  ```

## Constraints

- `A where condition` is the type of the values of `A` for which the condition is true.
- The condition is a `Bool` and can use the names before it:
  `(n: U24) where n != 0`, `(low: U24) × (high: U24) where low <= high`.
- The compiler must prove the condition. If it can't, that is an error; nothing is
  checked at run time. Testing the condition with `if` is one way to prove it.
- `claim condition;` in a block must be proven in the same way. The rest of the block can then
  rely on it. A claim has no effect when the program runs.
- `trust condition;` is believed without a proof, and isn't checked at run time either. If the
  condition is false, the program can do anything. It's an error if the compiler can prove that the
  condition is false.
- Conditions, claims, types and proofs only exist at compile time, so they can only use functions
  that are [sure to end](type-checking.md#what-only-the-compiler-runs-must-end).
- A constrained type is accepted wherever its condition implies the one that is needed.
  Two are equal when each implies the other.
- A constrained type uses the operations of its underlying type, and gets a result of the
  underlying type. It can't have instances of its own.

## Classes

- A class is a function from a type to a named product of operations. An instance is a
  value of that product.
- A type has at most one instance of a class. An instance can cover many types, as in
  `instance ∀A where A is Num. ∀B where B is Num. Num(A × B) := ...;`.
- A class can require another one: `class Ord: (T: $) where T is Eq -> $ := ...;`.
- `T is Num` is a `Bool`, true when `T` has an instance of `Num`. It is known at compile
  time. Where it is known to be true, the class's operations work on `T`, as in
  `∀T where T is Num. T -> T ~> T`.
- `T::zero` reaches a member. If several classes of `T` have one, name the class:
  `Add(T)::zero`.
- The standard file has the classes `Add`, `Sub`, `Mul`, `Num`, `Div`, `Eq`, `Ord` and `Clone`, with
  instances for integers. `+` on any other type uses the instance of a class that has `(+)`, and so
  on for the other operators. `&&`, `||` and `!` only work on `Bool`.
- Products and sums have `Eq` and `Ord` if all their parts do, and can't have other instances of
  them. Products are compared part by part, and the first part that differs decides. In a sum,
  earlier cases come first. `Option` and `Box` take over both, so `none` comes before `some`.
- `==` must be reflexive, symmetric and transitive, and `<=` must be a total order in which `a == b`
  means the same as `a <= b && b <= a`. Instances of `Eq` and `Ord` prove that with
  [laws](type-checking.md#the-laws-of-eq-and-ord).
- `a != b` means `!(a == b)`, `a > b` means `!(a <= b)`, `a >= b` means `b <= a`, and `a < b`
  means `!(b <= a)`, for every type.
- A part of a class can be a law: a function whose type promises something about the others, as in
  `reflexive: (x: T) -> Unit where T::same(x)(x)`. An instance proves it by defining it. Laws only
  matter to the compiler, and aren't part of the finished program.
- A part of a class can have a default, as in `(name: Type := value)`, which can use the other
  parts. An instance that leaves the part out gets the default.
- `instance Eq(Meters);` takes over the instance of what the `type` contains. It works for
  every class. Without that, a new type has no instances of its own.

```ogre
type Meters := U24;
instance Eq(Meters);

instance Add(U24 × U24) := (
    (+) := (a, b) => (c, d) => (a + c, b + d),
    zero := (0, 0),
);

const add_zero: ∀T where T is Add. T -> T := x => T::zero + x;
```

## Actions

- An action is an ordinary value, such as an `IO(U24)`, which produces a `U24` when run.
  Naming or passing an action doesn't run it.
- `Monad` is the class of types whose actions can be joined. `M::pure(x)` does nothing but
  give `x`. `a >>= f` runs `a`, passes its result to `f`, and runs the action `f` returns.
- `@{ ... }` joins steps into one action, for any type `M` where `M is Monad`. `M` follows
  from the steps or from the type expected of the block, and all steps share it.

| In `@{ }` | Meaning |
| --- | --- |
| `let x <- a; rest` | `a >>= x => rest` |
| `a; rest` | `a >>= _ => rest` |
| `let x := v; rest` | names `v`, as in `{ }` |
| `claim c; rest` | proves `c`, as in `{ }` |
| `trust c; rest` | believes `c`, as in `{ }` |
| final `a` | `a` |
| `ret x;` | `M::pure(x)` |
| `ret;`, or no final action | `M::pure(())` |
| `if c then a` as a step or final action | `if c then a else M::pure(())` |

- The branches of an `if` that is a step can leave out `else` too, as in
  `if a then b else if c then d`.
- A step other than the last whose result isn't `()` gives a warning, since nothing uses it.
  `let _ <- a;` drops a result on purpose.
- `@{ }` and `>>=` always use the standard `Monad`. The compiler supplies its instance for `IO`.
- `ret` ends only the block directly around it. Statements after it never run, which is a
  warning.
- A plain block inside `@{ }` is pure and can't use `<-` or `ret`.
- With `Option`, a step that is `none` ends the block with `none`.
- `M::loop(start)(step)` is a [loop](#loops) whose `step` returns an action. `forever(make)` repeats
  the action that `make` returns without an end:

  ```ogre
  const count: Int -> IO(Int) := n => IO::loop((n, 0))((left, total) => @{
      ret if left <= 0 then Step::done(total) else Step::again((left - 1, total + 1));
  });
  const spin: IO(Unit) := forever(() => IO::pure(()));
  ```
- Running a program runs its constant `main: IO(Unit)`.

```ogre
class Monad: ($ -> $) -> $ := M =>
    (pure: ∀A. A -> M(A))
    × ((>>=): ∀A. ∀B. M(A) -> (A ~> M(B)) ~> M(B));    # and `loop`, which follows from these

instance Monad(Option) := (
    pure := x => Option::some(x),
    (>>=) := maybe => next => match {
        Option::none() => Option::none(),
        Option::some(x) => next(x),
    }(maybe),
);

const add_both: Option(U24) -> Option(U24) -> Option(U24) := a => b => @{
    let x <- a;
    let y <- b;
    ret x + y;
};
```

## Warnings

A warning doesn't stop a program from compiling. Each kind of warning can be turned off or made
an error. That is up to the programmer, so it isn't part of the source. For now it's an
[option](type-checking.md#warnings) of `ogre check` and `ogre lsp`, and there is no file for it yet.

## Easy to mix up

- `{ a; b }` discards the value `a` and has the value `b`. `@{ a; b }` runs `a`, discards
  its result, and then runs `b`. Since computing `a` in a plain block has no effect, that is
  a warning. `let _ := a;` discards it on purpose.
- A named product can still be read by position, but a named sum's cases are chosen only
  by name.
- Names are part of a product's or sum's type. Everywhere else, renaming changes nothing.
