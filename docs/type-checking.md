# Type checking

The `checker` crate works out the type of every expression in a file. `check` takes a
`ParsedFile` and its `Resolution`, and returns the type of each declaration and a list of
diagnostics. The [semantics](semantics.md) say what each form means.

## Types are values

A type is a value that exists only at compile time, and it has a type itself: `U24` has type
`$`, and `$ -> $` has type `$$`. To check a type such as `Endo(U24)`, the checker runs `Endo`.
It gives up after a fixed number of steps, which is an error.

- `const` only names a type, so two names for one type are interchangeable.
- `type` makes a new type, equal only to itself with equal arguments.
- Products and sums are equal when their parts have the same names and types in the same
  order.
- `U24` is `U(24)`. A width can be any computed `Nat` except 0.

## Working out types

- A constant's type comes from its own definition, never from the places that use it.
- Within one constant, any use can decide the type of a name.
- A number takes its type from its surroundings and must fit in it. If nothing decides, it
  is a `Nat`, which exists only at compile time.
- Any other type that nothing decides must be stated, as in `const same := x => x;`. Nothing
  is made generic automatically.
- A constant that refers to itself, even through another one, states its type. A `type`
  without a stated kind has kind `$`.

Names of values are `snake_case`, names of types `TitleCase`, and names of kinds start with
`$`. A function is written like what it finally returns.

An error leaves a type unknown, and an unknown type fits everything, so one mistake is
reported once.

## Not checked yet

Generics, classes, `@{ }` and `where` aren't supported yet, and neither are types that depend
on the value of an argument, such as `(n: Nat) -> U(n)`, or numbers with a fraction, strings
and characters. A declaration that uses one of these gets the warning `NotChecked` at the
first such place. The rest of it is still checked, unless its stated type is what isn't
supported.
