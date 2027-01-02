# Ogre Lite syntax

How declarations, functions, types and blocks are written. What they mean is in
[semantics](semantics.md), operators and precedence are in the
[expression parser](expression-spec.md), and there are plenty of
[examples](lite-syntax-examples.md).

## Files

A file is a list of `const`, `type`, `class` and `instance` declarations, in any order. It can
be empty. There are no statements at the top of a file, and no special form for functions: a
function is a `const` like any other value.

```ogre
const name: Type := expression;
```

The value is required. The type can be left out if the value makes it clear, as in
`const five := add(2)(3);`, but not in `const five := 5;` or `const f := x => x;`.

Declarations can refer to each other in any order, and functions can be recursive.

## Names

| Names of | Look like | Token |
| --- | --- | --- |
| Values | `snake_case` | `Ident` |
| Types | `TitleCase` | `ProperIdent` |
| Anything above types | `$Name` | `UniverseIdent` |

A function is named after what it finally returns: `add` returns a value, `Endo` a type. They
all share one namespace.

`type` and `class` need a `TitleCase` name. The parser takes any of the three after `const` and
`let`, since only the type checker knows which one fits.

`_` alone is a pattern that discards a value, so it can't name a declaration. `_count` is an
ordinary name.

The keywords are `const`, `type`, `class`, `instance`, `where`, `is`, `let`, `ret`, `if`,
`then`, `else`, `match`, `claim` and `trust`. `loop`, `cardinality`, `bytes` and `bits` are reserved.
`fun` and `fn` are ordinary names, and so is `Bool`, which comes from the
[standard file](name-resolution.md#the-standard-file).

## Integers

`U24` is an unsigned integer with 24 bits and `I13` a signed one with 13. Any width works,
not only powers of two. `U0` and `I0` only have the value 0. These names can't be redefined.

`Int` has every whole number, however large, and `Nat` those that aren't negative. A width is a
`Nat`.

`-7` is a single number if nothing separates the `-` from it. Elsewhere `-` is an operator, which is
applied after `**`:

```ogre
-2 ** 2   // 4
- 2 ** 2  // -4
-n ** 2   // -(n ** 2)
n -2      // n - 2
```

## Local names

`let` works like `const`, but only inside a block:

```ogre
let total: U24 := a + b;
let (first, second) := pair;
let _ := ignored;
```

The name can be used after its `let`, and can hide an earlier one. Nothing can be reassigned.

`let` and `const` can also name a type: after `const Word := U24;`, `Word` and `U24` are the
same type. `type UserId := U24;` makes a new type instead. It works in files and blocks, and can
state a kind: `type Boxed: $ -> $ := T => T;`.

## Closures, calls, and currying

A closure is `pattern => body` and takes one argument. To take two, return another closure:
`x => y => x + y` is `x => (y => x + y)`.

The body goes on as far as it can, up to a comma, semicolon or closing bracket. That makes
`1 + x => x` mean `1 + (x => x)`, and a closure that is called right away needs parentheses.
Braces are only needed for a body with several steps.

A pattern is one of these, with or without parentheses:

- a name, which is always new, even if a constant such as `true` has it;
- `_` or `()`;
- a literal such as `0` or `-1`;
- a tuple of patterns;
- a call such as `Type::name(pattern)`.

In parentheses it can state its type: `(n: U24) => n + 1`, or `(a: U24, _) => a`. The type of the
result goes in the type of the constant.

`match` joins closures into one function, which calls the first whose pattern fits:

```ogre
const describe: U24 -> U24 := match { 0 => 10, n => n };
```

A comma after the last closure is optional. Since a `match` is a function, its argument comes
after it, as in `match { ... }(value)`. `match value { ... }` is an error.

`f(a)(b)` calls `f` with `a` and the result with `b`, so `f(a)` alone gives a function that
still needs `b`. `f(a, b)` passes one tuple, and `f()` passes `()`. The parenthesis has to touch
the function: `f (a)` is an error.

`(a, b)` is a tuple, of any length from two up, and `()` is the only value of `Unit`.

## Types

Types are parsed by the same rules as values. That's why type arguments are calls: `U(24)`,
`IO(U24)`, `Pair(U3)(U24)`.

| Type | Values |
| --- | --- |
| `A -> B` | Functions from `A` to `B` |
| `A × B` | Tuples such as `(a, b)` |
| `A ⨿ B` | A value of either type |
| `∀T. body` | Values that have the type `body` for every `T` |
| `A where condition` | The values of `A` for which the condition is true |
| `$` | Ordinary types |
| `$$` | Kinds, such as `$` and `$ -> $` |

`×`, `⨿` and `∀` can be typed as `><`, `<+>` and `forall`.

- `A -> B -> C` is `A -> (B -> C)`. `->` binds more loosely than the other operators.
- `×` binds tighter than `⨿`, and both bind tighter than `where`. They don't nest on their own:
  `A × B × C` has three parts, and `(A × B) × C` has two.
- Parts can have names, each in its own parentheses: `(x: U24) × (y: U24)`, or
  `(none: Unit) ⨿ (some: T)`. `(value: U24)` is a product with one part, while `(U24)` is just
  `U24` in parentheses.
- The body of `∀` goes on as far as it can. `∀(n: Nat). body` is for something other than a type.
- `(a: A) -> B` names the argument, and `B` can use it. Before `->`, `where` or `=>`, and after
  `∀`, `(a: A)` is always a name like this. For a product, add parentheses: `((a: A)) -> B`.
- A condition is a `Bool` that can use the names before it: `(n: U24) where n != 0`, or
  `(low: U24) × (high: U24) where low <= high`. `where` binds tighter than `->`, so
  `(n: U24) where n != 0 -> U24` is a function.
- `∀` can have a condition as well: `∀T where T is Num. T -> T`. Its dot needs a space after it,
  because `Num.T` would read a part of `Num`.
- `T is Num` is a `Bool`: whether `T` has an instance of the class `Num`.

### Making and using values

`(x := 1, y := 2)` is a tuple with names, a value of `(x: U24) × (y: U24)`.

`value.name` reads a part, and `Type::name` finds a name that belongs to a type. Parts also have
positions, counted from 0: `pair.0`, or `nested.0.1` for a tuple in a tuple. The cases of a sum
without names are chosen the same way, as in `Either::0(5)`.

Every `type` has a function `new`, and a sum also has one for each case:

```ogre
type Point := (x: U24) × (y: U24);
type Option: $ -> $ := T => (none: Unit) ⨿ (some: T);

const start := Point::new(x := 1, y := 2);
const found: Option(U24) := Option::some(5);
const missing: Option(U24) := Option::none();
```

The same calls are patterns that take the value apart:
`let Point::new(x := a, y := _) := start;`.

## Classes

A class names operations, and an instance defines them for a type:

```ogre
class Num: $ -> $ := T => ((+): T -> T -> T) × (zero: T);

instance Num(U24 × U24) := (
    (+) := (a, b) => (c, d) => (a + c, b + d),
    zero := (0, 0),
);

const sum: ∀T where T is Num. T -> T -> T := x => y => x + y;
```

A class is a function from a type to a product, and states its kind. An instance is a value of
that product. After `instance` comes the class applied to the type, without a type annotation.

With `∀`, an instance covers several types: `instance ∀A where A is Num. Num(Option(A)) := ...;`.
Without a value, as in `instance Eq(Meters);`, it uses the instance of what the `type` contains.

A part of a class can have a default after its type, for instances that leave it out:

```ogre
class Compare: $ -> $ := T =>
    (same: T -> T -> Bool)
    × (differ: T -> T -> Bool := a => b => !same(a)(b));

instance Compare(U8) := (same := a => b => a == b);
```

Nothing else can have a default, such as the parts of a `type` or the argument of a function.

`(+)` is the function behind `+`, so `(+)(2)(3)` is `2 + 3`. This works for every operator with
two sides, and it can also be the name of a part, as above. Not every operator can be [part of a
class](type-checking.md#classes-and-instances).

## Blocks

A block is an expression. It holds statements, and its value is the expression at the end, the
one without a semicolon. If there is none, the value is `()`.

```ogre
{
    let double := n + n;
    double + 1
}
```

- `claim condition;` states something that the compiler [must prove](semantics.md#constraints).
  `trust condition;` states something that it believes.
- A block used as a statement doesn't need a semicolon. At the end, it gives the outer block its
  value.
- An expression can start with a block and go on after it: `{ x } + 1`.
- Line breaks don't end anything. Extra semicolons are allowed.
- There is no early return in `{ }`. Use `if`.

## Actions

A value of type `IO(U24)` is an action that gives a `U24` when it runs. Naming it or passing it
to a function doesn't run it.

`@{ }` joins actions into one that runs them in order. On top of what a plain block has, it has:

- `let name <- action;`, which runs an action and names its result. The left side works as it
  does with `:=`. There can't be a space in `<-`; anywhere else, `a <-b` is a comparison.
- `ret value;`, which ends the block with a value. `ret;` ends it with `()`.

An expression at the end is the last action, and its result is the result of the block. Without
one, the result is `()`. An `if` that is a step doesn't need an `else`, and neither do its
branches.

The `@` belongs to the block right after it, not to the blocks inside:

```ogre
if ready then @{ start; } else @{ wait; }
```

Inside a plain block, `<-` and `ret` are errors, even if there is an `@{ }` around it. `ret` ends
only the `@{ }` it's in. Statements after it are a warning.

`@{ }` isn't just for `IO`. It works for any type with an instance of
[`Monad`](semantics.md#actions).

## Conditionals

`if condition then a else b` is an expression, and the condition and branches can be any
expression. The parser accepts it without `else`, but the type checker only does so for a step
in `@{ }`.

Each part takes everything it can, so `if x then { a } else { b } + 1` adds to the second
branch. Put the `if` in parentheses to add to its result. An `else` belongs to the nearest `if`
that can take it.

The condition can also come after: `a if condition else b`. This binds more loosely than every
operator, so `a + 1 if x else b` picks `a + 1` or `b`. In `a if b if c`, the condition is
`b if c`.

A block, or an `if` that ends with one, doesn't need a semicolon as a statement. If an `if`
follows, the parser looks for its `then`:

- `{ a } if x then b` is two statements;
- `{ a } if x else b` is one.

After anything else, a new `if` needs a semicolon before it.

## Documentation comments

Comments with `///` or `/** */` are documentation for the declaration after them. A code block in
one is an example in Ogre, which editors colour like other code:

````ogre
/// Adds two numbers.
///
/// ```
/// const five := add(2)(3);
/// ```
const add: U24 -> U24 -> U24 := x => y => x + y;
````

The language can also be written out, as ` ```ogre `. ` ```error ` is for an example that is wrong on
purpose. A block in any other language, such as ` ```text `, stays plain.

Each example is checked separately. It can use declarations from the surrounding file and the
prelude, and its own declarations hide those names. An example beginning with `const`, `type`,
`class`, or `instance` is a file; otherwise it is one expression, which may be a block. Leading
comments don't affect this choice. Examples don't share their declarations with one another.

`ogre check` and the language server report example errors at their positions in the comment.
An `error` example must produce at least one error; its expected diagnostics are suppressed.
Warnings alone don't satisfy `error`. Inline backtick text isn't checked.

Inside examples, the language server colours names by their resolved roles and shows their types
on hover. Definition, references, and rename respect each example's scope. Renaming a surrounding
declaration also changes its uses in examples; renaming an example-local name affects only that
example. A rename that would capture another name is refused.

## AST and public API

Expressions and statements live in two arenas, indexed by `ExprId` and `StmtId`. A child is
always added before its parent.

- Types and patterns are ordinary expression nodes. Patterns are checked once the parser reaches
  the `=>` or binding that uses them.
- `×` and `⨿` are `Compound` nodes with a flat list of parts.
- `let x <- a;` is a `Bind` statement, separate from `Let`.
- A type that was left out is `None`. One that is missing after a `:` is an `Error` node, as is a
  missing name.
- Nodes keep the spans of their keywords and punctuation, or `None` for what is missing.

`ParsedFile` borrows the source and owns the AST, declarations, tokens and diagnostics.
`ParsedExpression` is the same for one expression, with a root instead of declarations.

`Parser::new(source)` and `Parser::from_tokens(source, tokens)` take options through
`with_options`. `parse_file` and `parse_expression` then do the work and return a `Result`, which
is only an error if the tokens don't fit the source. Mistakes in the source are diagnostics.

There are also functions for the common cases: `parse_file`, `parse_file_with_options`,
`parse_file_tokens` and `parse_file_tokens_with_options`, and the
[same for expressions](expression-spec.md#workspace-and-api). The ones without tokens return the
result directly.

## Recovery and limits

After a mistake, the parser reports it and keeps what it can:

- A missing semicolon, name, value or branch doesn't affect what follows.
- `=` instead of `:=` is reported, and the binding is kept.
- `<-` and `ret` in the wrong block are kept, and so is the expression after a stray `@`, `then`
  or `else`.
- Something that isn't a pattern, or isn't a closure in a `match`, is kept as the expression it
  is. In `match value { ... }`, the value is skipped.
- Text between a condition and its `then` is skipped.
- `const`, `class` and `instance` end a block that was never closed, so the declarations after it
  survive. So does `type`, if no closing brace follows.

`max_nodes` counts expressions, statements and declarations together. `max_depth` counts nested
expressions, including each `else if`. When the parser reaches one of them it stops, but keeps
the finished declarations and every token and comment. The
[defaults](expression-spec.md#resource-limits) are the same for files and expressions.
