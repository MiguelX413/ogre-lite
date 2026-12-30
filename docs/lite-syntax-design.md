# Ogre Lite runtime syntax design

The parser implements this syntax contract. Semantic rules described here guide
future stages; they are not executed by parsing. This document supersedes
conflicting earlier interview proposals. See the [review examples](lite-syntax-examples.md).
Type functions and kinds are [deferred separately](lite-type-functions-exploration.md).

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

## Integers, aliases, and names

Primitive integer names are U or I followed by a positive arbitrary bit width,
not restricted to powers of two: U1, U3, U24, U257, I13. Unsigned N-bit values
range from 0 to 2^N-1; signed N-bit values use the two's-complement range.
Maximum supported width, canonical width spelling, overflow, conversions, and
literal defaults remain later semantic decisions.

Aliases use `type Name := Type;`, at file scope or inside blocks. They are
transparent and may name function types. File aliases are visible throughout
the file. Local aliases have declaration-order visibility, may shadow outer
aliases, and reject duplicate aliases in the same scope. Alias cycles are later
errors. Primitive integer type names cannot be redefined.

Types and values share one namespace. Type aliases use uppercase-starting
ProperIdent names. Const/let bindings and lambda parameters use ordinary Ident
names, starting with lowercase letters or underscores, preserving existing
lexical casing rules and validity metadata. `_count` is valid; standalone _ is
only a discarded local binding or unnamed parameter, never a const or alias name.
This supersedes allowing either identifier category for declarations/parameters.

Bool is not a special language type or keyword. Core source defines
`type Bool := U1; const true: Bool := 1; const false: Bool := 0;` through ordinary
language facilities. Comparison results are U1. Module/import/prelude loading
rules remain deferred. Both fun and fn are ordinary identifiers. Const, type, let, ret,
if, then, and else are keywords.

## Constants and local bindings

Files contain source-ordered const declarations and type aliases, not executable
statements or named-function declarations. Empty files are valid; main has no
parser-specific status. There are no prototypes or bodyless declarations.

Constants use `const name: Type := expression;`, with the binding annotation
optional when the initializer is a lambda with every parameter type and the final
body result explicitly annotated. Initializers are mandatory. Constants are
compile-time values; lambda expressions count without executing their bodies.
No runtime global initialization is introduced. The evaluator's operations are
not selected yet.

Locals use `let name := expression;` or `let name: Type := expression;`. They are
immutable, require initializers, and enter scope after their initializer. Local
bindings may shadow preceding bindings, parameters, or outer locals. `let _`
discards its initializer; const _ is invalid. Const is file-only and let block-only.

## Lambdas, calls, and currying

Lambda syntax is `|parameters| expression`, with optional individual parameter
annotations, unnamed _ slots, and trailing commas. Both `|| body` and `| | body`
are zero-parameter forms. An optional `=> Type` annotates the final body's result,
with either a block or unbraced expression after it. Function types use ->.

Lambdas are first-class values with immutable by-value captures retained for as
long as needed, including when returned. No capture annotations or user-facing
lifetime parameters are required. Mutable captures and storage implementation
are deferred.

Currying is fundamental: `|x, y| body` means `|x| |y| body` and `(A, B) -> C` means
`(A) -> (B) -> C`. A call passes one argument, so `f(a)(b)` passes two in turn. Partial application returns
the remaining function. Evaluation is incremental: evaluate f, evaluate a, apply,
then evaluate b and apply again. `f(a, b)` passes one tuple instead, and `f()` passes
unit. The parenthesis must touch the function; `f (a)` is an error.

Unbraced lambda bodies include the full expression through an enclosing comma,
semicolon, closer, or EOF. Immediate lambda invocation requires grouping.
Bars introduce lambdas in operand position, preserving infix | otherwise; no new
|| token is introduced. File names are visible throughout the file, permitting
forward references and recursion through function bodies. Later analysis rejects
constant-value dependency cycles.

Function types nest, associate right, support grouping and trailing parameter
commas, and have zero-argument forms `() -> Type`. `(a, b)` is a tuple value of any
length; tuple types remain deferred. Standalone () is the primitive unit type and value, distinct from a
zero-argument parameter list by context. Core may
define `type Unit := ();` through the ordinary alias mechanism.

A type name can take arguments, as in `IO(U24)`, `IO(())`, or `Pair(U3, U24,)`.
At least one argument is required, and a trailing comma is allowed. The opening
parenthesis must touch the name. After a space it isn't part of the type:
`|x| => U24 (x + 1)` returns `U24` and has the body `(x + 1)`, while
`|m| => IO(U24) m` returns `IO(U24)`.
`IO` is an ordinary name; which names accept arguments is a later type-checking rule.

Expected types supply lambda parameter/results. Local inference is monomorphic
within the enclosing function body, including later-use constraints. Missing or
incompatible inferred types are later errors. A missing lambda result annotation
means inference/contextual checking, not an implicit unit result.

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
its condition is false.

The marker applies only to the block right after it and doesn't extend to nested
blocks or conditional branches. Write
`if ready then @{ start; } else @{ wait; }`, and likewise
`@{ start; } if ready else @{ wait; }`. An unmarked block is pure even inside an
action block, so `<-` and `ret` are errors directly inside it. `ret` ends only the
action block that directly contains it, never an enclosing block or lambda.

The syntax isn't tied to IO. Which types it accepts is a later type-checking rule,
as is checking that steps are actions. Parsing retains unreachable syntax.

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
Lambda, Block, and If are expression nodes. If records its leading or trailing
form, its keyword spans, and an optional else branch. Blocks retain an optional `@`
span, ordered statements, and an optional final ExprId. `let name <- action;` is a
Bind statement, separate from Let.
Files retain ordered inline declarations referencing expressions. No FunctionId
arena is needed. Alias statements/file declarations retain inline type syntax.

Types are inline spanned Name, Apply, Unit, Function, Group, or Error nodes with boxed
children where necessary. Omitted annotations differ from malformed Error types. Preserve
missing parameter/type slots and distinguish ignored names from missing names.
Retain keyword, colon, :=, =>, ->, comma, bar, semicolon, and delimiter spans,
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
without accepting it as :=. Diagnose missing const type information unless a
complete explicit lambda signature supplies it.

Diagnose empty type argument lists. Unexpected text in a closed argument list is
skipped, retaining the arguments around it.

Retain misplaced `<-` bindings and returns with diagnostics. A marker without a block
is reported, and the expression after it is retained.

Recover missing lambda commas while retaining later parameters. Missing bars
before recognizable bodies preserve those bodies. Ambiguous cases may recover
conservatively. Const is a recovery boundary for unclosed blocks so later file
declarations survive. In file mode, a type alias also ends an unclosed block
when no matching block closer is ahead; aliases in balanced blocks remain local.

A missing `then` keeps the following branch. Unexpected text before a matching
`then` is skipped. Missing conditions and branches become Error nodes. A stray
`then` or `else` is reported, and the expression after it is retained.

Combined max_nodes counts expressions, statements, inline types, and file
declarations. Max_depth covers types, lambdas, blocks,
and conditionals, including each link of an `else if` chain. Defaults remain depth
256, nodes 100,000, diagnostics 100. Hard limits stop structural parsing, preserve
completed file declarations and all tokens/comments, and maintain the expression
root guarantee. Existing diagnostic ordering/truncation and token validation stay.
Recursive expression parsing and boxed-type operations use checked stack growth,
including cloning, comparison, formatting, and destruction. Large custom depths
can grow beyond the initial thread stack while retaining the configured budgets.
The extra stack storage uses memory; growth does not bypass resource limits.

Tests cover keywords, lambdas/types/currying syntax, aliases, blocks, statements,
raw metadata/spans, recovery, API equivalence, supplied buffers, and shared budgets.
The first Ogre code block in the example catalog is parsed by the test suite.
Comments are preserved as source-ordered AST trivia. Token validation, limits,
and builder access remain available to tools without running semantic analysis.
