# Name resolution

The `resolver` crate works out what each name in a parsed file refers to. `resolve` takes a
`ParsedFile` and returns a `Resolution`, which gives the `Definition` of each Name node:

| Definition | Refers to |
| --- | --- |
| `Local` | The Name node that introduces a local name |
| `Declaration` | A declaration in the file, by index |
| `Prelude` | A declaration in the standard file, by index |
| `Builtin` | `U`, `I`, `Unit`, `Int`, `IO`, `Lifetime`, `Ref`, `foreign`, or an integer type such as `U24` |

The first of these that has the name is used. Types and values share one set of names.

`local` says how a Name node introduces a local name, for example as an argument or by a `let`.

## Scopes

- A declaration is visible in the whole file, including before it.
- A `let` or local `type` is visible from its semicolon to the end of the block. Its own
  type and value can't use it.
- The names in a closure's pattern are visible in its body. A pattern always introduces new
  names, even where a constant has the same name.
- The name in `∀T.` or `∀(n: Nat).` is visible in its condition and body. When a binding's
  type starts with `∀`, the name is also visible in the value:
  `const add_zero: ∀T where T is Num. T -> T := x => T::zero + x;`.
- `(a: A)` before `->` names a value for the result type. The parts of a product are visible
  in later parts, in its `where`, and in the result type if the product is an argument. None
  of these are visible in a binding's value, or outside parentheses around the whole
  product. The cases of a sum aren't visible anywhere.

An inner name hides an outer one.

## The standard file

[`prelude.ogre`](../resolver/src/prelude.ogre) is part of the compiler. Every file can use
its names: `Bool`, `true`, `false`, `Option`, `Box`, `Pointer`, `Step`, `loop`, `forever`, names such as
`CInt`, and the classes `Monad`, `Add`, `Sub`, `Mul`, `Num`, `Div`, `Clone`, `Copy`, `Drop`,
`Foreign`, `Eq` and `Ord`. A file that defines one of these names uses its own definition. Functions
such as `print` aren't included, since nothing can define them yet.

`@{ }` and `>>=` always use the standard `Monad`, and `if`, `&&`, `||` and comparisons the standard
`Bool`, whatever the file defines.

## Diagnostics

| Kind | Reported for |
| --- | --- |
| `UnknownName` | A name with no definition |
| `AlreadyDeclared` | A second declaration with the same name; uses refer to the first |
| `RepeatedInPattern` | A name used twice in one pattern, as in `(a, a) => a` |
| `ReservedInteger` | A definition of a name such as `U24` |
| `Lint(UnusedName)` | A `let` name or closure argument that nothing uses |

`earlier` gives the first definition of a repeated name. Diagnostics are in source order.
A file with syntax errors is resolved as far as it was parsed.

The lints are warnings unless `resolve_with_lints` is given another level for them.
`UnusedName` never reports a name starting with `_`, a declaration, a local type, or a name
in a type. It also catches patterns meant to compare with a constant: in
`match { true => 1, false => 0 }`, both names are new and unused.

Names after `.` and `::` and the names of parts in `(x := 1)` are left for type checking, since
they need types. So are constants that depend on their own value.
