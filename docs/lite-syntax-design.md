# Ogre Lite runtime syntax design

The parser implements this syntax contract. Semantic rules described here guide
future stages; they are not executed by parsing. This document supersedes
conflicting earlier interview proposals. See the [review examples](lite-syntax-examples.md).

## Scope and delivery

Continue in this checkout from the existing compiler work. Push future work only
to `git@github.com:MiguelX413/ogre-lite.git`, preserving the other repositories.
Implement syntax, ASTs, structured diagnostics, recovery, and limits in this stage.
Type checking, inference, const evaluation, capture storage, and code generation
are later implementation stages. Document their agreed behavior without claiming
that the parser implements it.

Before each implementation commit, review all uncommitted changes for correctness,
soundness, simplicity, and natural, accurate documentation/comments/examples.
Run the actual CI checks locally, commit, push to Lite, then start the next
increment. Preserve existing lint preferences. The runtime syntax foundation was approved before implementation.

## Integers, type declarations, and names

Primitive integer names are U or I followed by a positive arbitrary bit width,
not restricted to powers of two: U1, U3, U24, U257, I13. Unsigned N-bit values
range from 0 to 2^N-1; signed N-bit values use the two's-complement range.
Maximum supported width, canonical width spelling, conversions, and
literal defaults remain later semantic decisions.

`const` and `let` name types the same way they name values: after
`const Word := U24;`, `Word` and `U24` are the same type. `type UserId := U24;`
instead declares a type distinct from U24 and every other type. It can appear at file
scope or inside a block, and can state a kind: `type Boxed: $ -> $ := T => T;`.
Primitive integer type names cannot be redefined.

Everything shares one namespace. A name's spelling follows what it stands for, and a
function's follows what it finally returns: `add` returns a value, `Endo` a type.

- Values use Ident names, starting with a lowercase letter or an underscore.
- Types use ProperIdent names, starting with an uppercase letter.
- Anything above types uses `$` followed by a ProperIdent name.

The parser requires a ProperIdent name after `type`. For `const` and `let` it accepts
all three; checking the spelling needs types. Validity metadata from lexical analysis
is kept. `_count` is a valid name, while standalone _ is a pattern that discards a
value and can't name a declaration.

Bool is not a special language type or keyword. The
[standard file](name-resolution.md#the-standard-file) defines
`const Bool := U1; const true: Bool := 1; const false: Bool := 0;` through ordinary
language facilities. Comparison results are U1. Modules and imports
remain deferred. Both fun and fn are ordinary identifiers. Const, type, class,
instance, where, is, let, ret, if, then, else, and match are keywords.

## Constants and local bindings

Files contain source-ordered const, type, class, and instance declarations, not
executable statements or named-function declarations. Empty files are valid; a program runs
its constant `main: IO(Unit)`, which has no parser-specific status. There are no
prototypes or bodyless declarations.

Constants use `const name: Type := expression;`. The type can be omitted if the
expression makes it clear, as in `const five := add(2)(3);`, but not in
`const five := 5;` or `const f := x => x;`. Initializers are mandatory. Constants are compile-time
values; closures count without executing their bodies.
No runtime global initialization is introduced. The evaluator's operations are
not selected yet.

Locals use `let name := expression;` or `let name: Type := expression;`. They are
immutable, require initializers, and enter scope after their initializer. Local
bindings may shadow preceding bindings, parameters, or outer locals. `let _`
discards its initializer, and `let (a, b) := pair;` takes a tuple apart. A const needs
a single name. Const is file-only and let block-only.

## Closures, calls, and currying

A closure is written `pattern => body` and takes exactly one argument. A function of
several arguments returns another function: `x => y => x + y` means
`x => (y => x + y)`. The body is any expression and extends as far as it can, through
an enclosing comma, semicolon, closer, or EOF. Braces are only needed for several
steps. A closure can be an operand, so `1 + x => x` means `1 + (x => x)`; calling one
immediately requires grouping. Function types use `->`.

The pattern is a name, `_`, `()`, a literal such as `0` or `-1`, a tuple of patterns, or
a call such as `Type::name(pattern)`, any of them in parentheses. A name is always new,
even if a constant such as `true` has it.
In parentheses a pattern can also state its type: `(n: U24) => n + 1` or
`(a: U24, _) => a`. Result types belong in the type of the name being defined. `_` is
an error outside a pattern, and so is `: Type` in a tuple such as `(a: U24, b)`, although
the expression around them is retained.
Whether a pattern can fail to match, and duplicate names in one, are later checks.

`match { 0 => 10, n => n }` joins closures into one function, which calls the first whose
pattern fits its argument. It is used like any function: `match { ... }(value)`. Commas
separate the closures, with an optional one at the end. The value can't come first, as in
`match value { ... }`.

Closures are first-class values with immutable by-value captures retained for as
long as needed, including when returned. No capture annotations or user-facing
lifetime parameters are required. Mutable captures and storage implementation
are deferred.

A call passes one argument, so `f(a)(b)` passes two in turn, and partial application
returns the remaining function. Evaluation is incremental: evaluate f, evaluate a,
apply, then evaluate b and apply again. `f(a, b)` passes one tuple instead, and `f()`
passes unit. The parenthesis must touch the function; `f (a)` is an error.

File names are visible throughout the file, permitting forward references and
recursion through function bodies. Later analysis rejects constant-value dependency
cycles.

`(a, b)` is a tuple value of any length, whose entries can be named. `()` is the only value of the type `Unit`.

## Types

Types are ordinary expressions, parsed by the same rules as values. Whether an
expression in a type's position names a type is a later check.

- `A -> B` is the type of functions from `A` to `B`. It associates to the right, so
  `A -> B -> C` means `A -> (B -> C)`, and binds more loosely than other operators.
  It is separate from `=>` because a function can return a type: `T => T -> T` takes a
  type and returns the type `T -> T`.
- Type arguments are calls, as in `U(24)`, `IO(U24)`, or `Pair(U3)(U24)`. The names and
  the arguments they accept are later checks.
- `$` is the type of ordinary types, `$$` is the type of `$`, and so on. `$ -> $` is the
  type of a function from types to types. Names for these start with `$`: `$Wrapper`.

- `A × B` is the type of pairs such as `(a, b)`, and `A ⨿ B` holds a value of either.
  They can be typed as `><` and `<+>`. Both take any number of types and stay flat:
  `A × B × C` is the type of `(a, b, c)`, while `(A × B) × C` is the type of
  `((a, b), c)`. `×` binds tighter than `⨿`, and both bind more loosely than other
  operators but tighter than `where`.
- The parts can be named, each in its own parentheses: `(x: U24) × (y: U24)` or
  `(none: Unit) ⨿ (some: T)`.
- `∀T. body` is a type that holds for any type `T`: `∀T. T -> T` is the type of `x => x`.
  The type is never passed as an argument. `∀(n: Nat). body` states what is being
  chosen, so it can also be a value. The body extends as far as it can. `forall` is
  another spelling of `∀`.
- `(value: U24)` by itself is a product with one part, whose value is `(value := 5)`.
  Without a name, `(U24)` is only grouping.
- `(a: A) -> B` names the argument so that `B` can refer to it. Before `->`, `where`, or
  `=>`, and after `∀`, `(a: A)` names a value of type `A` instead of making a product.
  Another pair of parentheses makes it a product again: `((a: A)) -> B`.
- `A where condition` is the type of the values of `A` for which the condition is true.
  The condition is a Bool that can use the names before it: `(n: U24) where n != 0`,
  `(low: U24) × (high: U24) where low <= high`, or `(n: U24) where is_nonzero(n)` with a
  condition defined elsewhere. `where` binds more loosely than operators but tighter than
  `->`, so `(n: U24) where n != 0 -> U24` takes a constrained argument.
- A `∀` can have a condition too: `∀T where T is Num. T -> T`. The dot after it needs a
  space, since `Num.T` would read a member.
- `T is Num` is a Bool, true when the type `T` has an instance of the class `Num`.

Constrained types are transparent: two with the same values are the same type, and a
value is accepted wherever its type's condition implies the expected one. When that
can't be established at compile time, the program is rejected; no runtime check is
inserted.

Types exist only at compile time.

### Making and using values

`(x := 1, y := 2)` is a tuple with named entries, a value of `(x: U24) × (y: U24)`.
`value.name` reads an entry, while `Type::name` looks up a name belonging to a type.
Every entry also has a position, counted from 0: `pair.0`, or `nested.0.1` for a tuple
inside another. The cases of a sum without names are chosen the same way, as in
`Either::0(5)`.

Values of a type declared with `type` are made by functions that belong to it. Every
type has `new`, and a sum also has one for each case:

```ogre
type Point := (x: U24) × (y: U24);
type Option: $ -> $ := T => (none: Unit) ⨿ (some: T);

const start := Point::new(x := 1, y := 2);
const found: Option(U24) := Option::some(5);
const missing: Option(U24) := Option::none();
```

Each case takes its contents, so a case holding Unit is called with `()`. The same
call is also a pattern, which takes a value apart: `let Point::new(x := a, y := _) := start;`.
Which names a type has, and whether patterns cover every case, are later checks.

Expected types supply the types of closure parameters and results. Local inference is monomorphic
within the enclosing function body, including later-use constraints. Missing or
incompatible inferred types are later errors.

## Classes

A class names operations that a type can supply, and an instance supplies them:

```ogre
class Num: $ -> $ := T => ((+): T -> T -> T) × (zero: T);

instance Num(U24 × U24) := (
    (+) := (a, b) => (c, d) => (a + c, b + d),
    zero := (0, 0),
);

const sum: ∀T where T is Num. T -> T -> T := x => y => x + y;
```

Both are file declarations. A class is a function from a type to the product of its
operations, so its name is a ProperIdent and it states its kind. An
instance is a value of that product; it names the class applied to the type and can't
state a type of its own. A `∀` with an optional condition can come before the class, to cover
several types: `instance ∀A where A is Num. Num(Option(A)) := ...;`.

An instance can end after its head, as in `instance Eq(Meters);`. It then takes over the
instance of what the `type` contains.

An operator in parentheses is an ordinary function, so `(+)(2)(3)` is `2 + 3`. This
works for every operator that takes two values. It can also name a part, as in the class
and instance above. [Type checking](type-checking.md) covers which operators a class can
have.

## Blocks

Blocks are general expressions, retaining statements and an optional final value.
A final expression supplies the block value; semicolons discard values. Empty
blocks or blocks without a final expression yield unit. Non-final bare blocks may
omit semicolons and discard their result; final bare blocks supply their result.
Expressions beginning with blocks continue through valid operators/postfix forms.
Newlines remain whitespace. Repeated semicolons are retained empty statements.

Plain blocks are pure and have no early return. Use a conditional to choose a value.

## Actions

Effects appear in types: a value of type `IO(U24)` is an action that produces a
U24 when run. Actions are ordinary values, so passing or naming one doesn't run
it. A single action needs no special syntax.

`@{ ... }` combines steps into one action. Its expression statements are actions
to run in order, discarding their results. Besides the statements of a plain block,
it allows:

- `let name <- action;` runs an action and names its result. An annotation and
  `_` work as they do with `:=`, which only names a value. The arrow is written
  without a space between `<` and `-`; elsewhere `a <-b` is still a comparison.
- `ret value;` ends the block with a value; `ret;` ends it with unit.

A final expression without a semicolon is an action that supplies the result.
Without one, the result is unit. As a step, `if` without `else` does nothing when
its condition is false, and the same goes for its branches.

The marker applies only to the block right after it and doesn't extend to nested
blocks or conditional branches. Write
`if ready then @{ start; } else @{ wait; }`, and likewise
`@{ start; } if ready else @{ wait; }`. An unmarked block is pure even inside an
action block, so `<-` and `ret` are errors directly inside it. `ret` ends only the
action block that directly contains it, never an enclosing block or closure.

The syntax isn't tied to IO: it works for any type with an instance of `Monad`, whose
`pure` and `>>=` join the steps. See the [semantics](semantics.md#actions). [Type
checking](type-checking.md#actions) covers which actions fit together. Statements after `ret` are retained with a
warning.

## Conditionals

`if condition then a else b` is an expression. The condition and both branches
may be any expression, with or without braces. `else` is optional; a conditional
without it yields unit. Type checking will later require a Bool condition and
compatible branches.

The condition and branches are whole expressions, so each takes all following
operators and calls: `if x then { a } else { b } + 1` adds to the else branch.
Group the conditional to use its result as an operand. `else` belongs to the
nearest `if` that can take it, and `else if` chains need no extra syntax.

The trailing form is `a if condition else b`, again with an optional `else`. It
binds more loosely than every operator, so `a + 1 if x else b` chooses between
`a + 1` and `b`. Its condition is also a whole expression: `a if b if c` means
`a if (b if c)`. A trailing conditional can itself be a condition:
`if a if b then c` means `if (a if b) then c`.

A non-final conditional may omit its semicolon when it ends with a block. If the
next token is `if`, a matching `then` makes it a new expression; without one, it
is a trailing `if`. Thus `{ a } if x then b` contains two expressions, while
`{ a } if x else b` is one. Statements not ending with a block still require
semicolons before a new `if`.

## AST and public API

The AST stores expressions and statements in separate arenas with ExprId and
StmtId indices. Children must exist before parents, including across arenas.
Closure, Match, Block, and If are expression nodes. A pattern is an ordinary expression
node, checked when the binding or `=>` that uses it is parsed. If records its leading or trailing
form, its keyword spans, and an optional else branch. Blocks retain an optional `@`
span, ordered statements, and an optional final ExprId. `let name <- action;` is a
Bind statement, separate from Let.
Files retain ordered inline declarations referencing expressions. No FunctionId
arena is needed.

Types are expression nodes too. `×` and `⨿` share the flat Compound node,
`->`, `∀`, `where`, and `is` have Arrow, ForAll, Where, and Is nodes, and `$` is a Universe node with its level. An omitted annotation differs from a missing type, which is an
Error expression. So is a missing name, while `_` is a Discard.
Retain keyword, colon, :=, =>, ->, comma, semicolon, and delimiter spans,
including explicit missing-punctuation data. Preserve borrowed raw leaves,
lexical metadata, all tokens, comments, and source-ordered structured diagnostics.

ParsedFile owns AST, declarations, tokens, and diagnostics while borrowing source;
no synthetic expression root is required. ParsedExpression keeps a valid root.

`Parser::new(source)` and `Parser::from_tokens(source, tokens)` return the same
consuming builder, with `with_options` and Result-returning `parse_file` and
`parse_expression` methods. Tokenization or structural token validation happens
lazily once at parsing.
Input errors are for inconsistent supplied buffers, not malformed source.
The file convenience APIs are `parse_file`, `parse_file_with_options`,
`parse_file_tokens`, and `parse_file_tokens_with_options`; existing expression
convenience APIs remain available.
Source convenience APIs return results directly; token APIs return Result.

## Recovery, limits, and acceptance

Missing required semicolons preserve following starters/closers. Retain malformed
bindings, missing syntax, and Error initializers. Consume wrong = with a diagnostic
without accepting it as :=.

Retain misplaced `<-` bindings and returns with diagnostics. A marker without a block
is reported, and the expression after it is retained.

An expression that isn't a pattern is retained where one is required, with a diagnostic. Const, class, and instance are recovery boundaries for unclosed
blocks so later file declarations survive. In file mode, a type declaration also ends an unclosed
block when no matching block closer is ahead; those in balanced blocks remain local.

Anything in `match { ... }` that isn't a closure is retained with a diagnostic. In
`match value { ... }` the value is skipped.

A missing `then` keeps the following branch. Unexpected text before a matching
`then` is skipped. Missing conditions and branches become Error nodes. A stray
`then` or `else` is reported, and the expression after it is retained.

Combined max_nodes counts expressions, statements, and file
declarations. Max_depth covers closures, blocks,
and conditionals, including each link of an `else if` chain. Defaults remain depth
256, nodes 100,000, diagnostics 100. Hard limits stop structural parsing, preserve
completed file declarations and all tokens/comments, and maintain the expression
root guarantee. Existing diagnostic ordering/truncation and token validation stay.
Recursive expression parsing uses checked stack growth. Large custom depths
can grow beyond the initial thread stack while retaining the configured budgets.
The extra stack storage uses memory; growth does not bypass resource limits.

Tests cover keywords, closures, patterns, types, declarations, classes, blocks, statements,
raw metadata/spans, recovery, API equivalence, supplied buffers, and shared budgets.
The first Ogre code block in the example catalog is parsed by the test suite.
Comments are preserved as source-ordered AST trivia. Token validation, limits,
and builder access remain available to tools without running semantic analysis.
