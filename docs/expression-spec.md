# Ogre Lite expression parser

The expression entry point parses one complete expression, including closures,
blocks, and unit values. File parsing and the extended grammar are covered by the
[Lite syntax specification](lite-syntax-design.md). Type checking and code
generation remain future work. Source text follows the
[lexical specification](lexical-spec.md).

## Workspace and API

The workspace separates shared types from their consumers:

| Crate | Responsibility |
| --- | --- |
| `syntax` | Source spans, token kinds, lexical validity metadata, and lint levels |
| `tokenizer` | Borrowed token iteration; re-exports the shared token types |
| `ast` | Expression nodes, typed IDs, comments, and arena construction |
| `parser` | Pratt expression parsing, recovery, and structured diagnostics |
| `resolver` | What each name in a file refers to; see [name resolution](name-resolution.md) |

Expression parsing has four convenience entry points:

```text
parse_expression(source: &str) -> ParsedExpression<'_>
parse_expression_with_options(source: &str, options: ParseOptions) -> ParsedExpression<'_>
parse_tokens(source: &str, tokens: Vec<Token<'_>>) -> Result<ParsedExpression<'_>, TokenInputError>
parse_tokens_with_options(source: &str, tokens: Vec<Token<'_>>, options: ParseOptions)
    -> Result<ParsedExpression<'_>, TokenInputError>
```

These signatures are abbreviated; token input and the result borrow from the
source lifetime. Source input tokenizes once. Token input consumes and retains
the supplied vector, allowing editors to reuse it for lexical highlighting.
Neither interface prints diagnostics or performs file I/O.

`ParsedExpression` owns an immutable `Ast`, a root `ExprId`, all tokens including
comments and EOF, and a diagnostic vector. It borrows the original source. The
`source`, `ast`, `root`, `tokens`, and `diagnostics` methods expose these fields
read-only; `has_errors` reports whether any diagnostic is an error. Even empty or
invalid source has a root, using an `Error` node when necessary.

### Token-input validation

Malformed source is a successful parse with diagnostics. A structurally
inconsistent token buffer instead returns `TokenInputError`, identifying the
reason and, where applicable, the token index. Validation checks:

- Ordered, nonoverlapping UTF-8 byte ranges within the supplied source.
- Exact line/column positions and matching lexeme text.
- Nonempty non-EOF tokens and gaps containing only ASCII whitespace.
- One final empty EOF token at the physical source end.
- Validity offsets within their lexemes, on UTF-8 boundaries, including offsets
  at the lexeme end for missing text.
- Token boundaries that do not split a CRLF pair.

Validation does not re-tokenize or prove token classifications. For example,
callers are responsible for supplying a correct keyword or operator kind.
Accepted lexemes are rebound to slices of the supplied source without copying
text. The original source must outlive the parsed result.

The consuming `Parser` builder also provides `parse_expression()` and
`parse_file()`. Construction is lazy; supplied tokens are checked at parse time.
Both builder parse methods return `Result` for consistency with supplied-token
validation. The source convenience functions avoid exposing that input error.
See the [file APIs](lite-syntax-design.md#ast-and-public-api) for their equivalents.

## Arena and source data

`Ast` stores expressions in an append-only vector addressed by opaque `ExprId`
values. IDs remain stable within their creating arena; they cannot identify nodes
across parses. Callers use checked `get` access or iterate over `(ExprId, &Expr)`.
`AstBuilder` provides construction for the parser and other clients, then
`finish` returns the immutable arena. Children must already exist when their
parent is allocated, preventing cycles. The builder checks byte spans, text, and
references; its caller supplies accurate line/column positions.

Each expression has a full `Span`, using the byte and line/scalar-column ranges
from the lexical specification. Unary, binary, and comparison operators have
separate symbol spans. Member names and their dots retain separate spans too.
Group, Tuple, Unit, Block, and Index nodes store opening spans and optional
closing spans; `None` records a missing closer rather than an invented source
delimiter. A Block also has a marker span when written `@{ … }`.

Node forms are `Error`, `Name`, `Operator`, `Literal`, `Unit`, `Group`, `Tuple`, `Closure`, `Match`, `Discard`, `Typed`, `Named`, `Compound`, `Arrow`, `ForAll`, `Is`, `Where`, `Universe`, `Block`,
`Unary`, `Binary`, `CompareChain`, `Call`, `Member`, `Associated`, and `Index`. Tuples also
retain comma spans. A Call refers to its callee and to the Unit, Group, or Tuple
node it passes. Statement nodes occupy a separate typed arena; types are
expressions. Names and literals retain borrowed raw text and their
lexical kind/validity metadata. Dedicated `UnaryOp`,
`BinaryOp`, and `ComparisonOp` enums contain only the operators for each form.
A Member with no recovered name retains its base and dot with `member = None`.

Comments, including documentation comments, remain in a source-ordered
collection accessible through `Ast::comments`. They are trivia during expression
parsing, never expression operands. The result retains trailing comments and
malformed comments as well.

## Grammar and precedence

Primary expressions include names, literals, blocks, `@{ … }` action
blocks, `if … then` conditionals, `match { … }` functions, and parenthesized expressions. Empty parentheses produce Unit;
an operator alone, as in `(+)`, is an Operator node for its function;
one expression in parentheses is a Group, and two or more separated by commas are
a Tuple. Tuples may have any length and a trailing comma, and they don't flatten:
`((a, b), c)` has two elements. `(a,)` is an error. A single named
element, `(x: A)` or `(x := a)`, is a Group around a Typed or Named node.

Calls, members, and indices accept arbitrary expression bases and chain from
left to right: `f(x).field[i](y)` and `(a + b)(x)` are syntactically valid.
Whether those operations make sense is determined later.

- A call passes one argument, the parenthesized expression touching the callee.
  `f(x)(y)` calls `f` and then its result, `f()` passes unit, and `f(a, b)` passes
  one tuple. `f((a, b))` means the same. Bare application `f x` is unsupported.
- The `(` or `[` must touch what it applies to. `f (x)` is parsed as a call but
  diagnosed. After a `}`, a separate `(` or `[` starts another expression instead,
  so `{ a } (b)` contains two.
- `value.name` is a Member and `Type::name` an Associated node. A position can take the
  name's place, as in `pair.0` or `Either::0`: decimal digits without underscores or
  leading zeros. Keywords and `_` are unsupported.
- Indexing requires exactly one expression. Empty indices, multiple indices,
  and slices are unsupported. An explicit Index node preserves the syntax for
  later desugaring to an overloadable operation; no dispatch protocol is chosen
  at this stage.

Precedence is listed from tightest to loosest:

| Operators/forms | Association |
| --- | --- |
| Postfix calls, members, `::` names, indices | Left |
| Unary `+ - ! ~` | Prefix |
| `**` | Right |
| `* / %` | Left |
| `+ -` | Left |
| `<< >>` | Left |
| `< <= > >=` | Relational chain |
| `is` | Left, alongside the relational operators |
| `==` `!=` | Equality chain |
| `&` | Left |
| `^` | Left |
| `\|` | Left |
| `&&` | Left |
| `\|\|` | Left |
| `>>=` | Left |
| `×` | Flat list |
| `⨿` | Flat list |
| `where` | Left |
| `->` | Right |
| Trailing `if … else` | Right |

Thus `-2 ** 2` is `(-2) ** 2`, `2 ** 3 ** 2` is `2 ** (3 ** 2)`,
`2 ** -3` is allowed, and `a + b << c` is `(a + b) << c`. Tokenizer aliases,
such as `不` for `!`, retain their operator meaning. No operator is evaluated by
the parser.

An operand followed by `=>` begins a closure, whose body includes the full following
expression. The operand must be a pattern; before `=>`, `-1` is one operand. See
[Closures](lite-syntax-design.md#closures-calls-and-currying).

`∀T. body` may also begin wherever an operand can, and its body includes the full
following expression. The name can have a condition, as in `∀T where T is Num. body`.
The dot that ends the condition must be followed by a space or a comment; one that
touches the next token reads a member, as in `∀(p: Point) where p.x > 0. body`.

An `if … then` conditional may appear wherever an operand can. Like a closure's
body, its last branch includes the full following expression. See
[Conditionals](lite-syntax-design.md#conditionals) for both forms.

All comparisons use CompareChain, even a single comparison. The node stores a
first operand followed by ordered operator/next-operand links. Later lowering
must evaluate each operand once and stop at the first false link: `a < b < c`
compares `a` with `b`, then `b` with `c`. Equality chains follow the same rule.
`a >>= f` passes the result of the action `a` to `f`. A closure on the right takes all
that follows, so `a >>= x => b >>= y => c` nests.

`&` and `|` combine bits. `a && b` means `if a then b else false`, and `a || b` means
`if a then true else b`, so the right side can rely on what the left side showed.
`T is Num` is an Is node rather than a link of a chain, and `is` can't be used as a
function the way `(<)` can.
Relational and equality precedence tiers remain separate: `a < b == c` compares
the result of `(a < b)` with `c`, rather than forming a mixed chain.

Assignment expressions, `∃`, `++`/`--`, and the special `%`/`|`
arithmetic variants are unsupported. `:=` and `=>` have defined roles in
bindings and closures; they are not binary expression operators.
`<-` is not a token. A `let` binding recognizes an adjacent `<` and `-` in place of `:=`,
including directly after the binding's type.
Unsupported operator tokens remain whole during recovery; `++x` is not
reinterpreted as two unary pluses.

## Diagnostics and recovery

Diagnostics have a `Severity`, a structured `DiagnosticKind`, a primary span, and related
`DiagnosticDetail` entries with their own kinds and spans. Rendering is a
separate responsibility. Lexical validation visits every retained token,
including comments and trailing input. Each malformed token produces one
lexical diagnostic containing all recorded issues. An Unknown token where an
operand is required produces both lexical and syntax diagnostics.

Malformed literals and names remain leaves with their original metadata.
Literal decoding, character-length checks, numeric conversion, overflow, name
resolution, and type checking remain later work.

Recovery preserves useful structure:

| Input | Recovered structure |
| --- | --- |
| `f(,x)` | A tuple with an Error element before `x` |
| `f(a,,b)` | A tuple with an Error element between `a` and `b` |
| `f(a b)` or `(a b)` | A tuple of both, with a missing-comma diagnostic |
| `f (x)` | A call, with a diagnostic at the separated parenthesis |
| `f(a[b)` | Index without `]`; the enclosing parentheses still consume `)` |
| `f(a @ [b(c], d)` | A tuple of `a` and `d`; recovery diagnoses the skipped mismatch |
| `items[i j]` | The first expression is retained; extra text is diagnosed |
| `@f(x)` | The call `f(x)`; the marker is diagnosed because no block follows |
| `∀T T` or `∀T where p.T` | A quantifier with a missing-dot diagnostic |
| `f(x) => a` | A closure whose parameter isn't a pattern |
| `match value { x => a }` | The match without its value |
| `value.` or `Type::` | Member or Associated with its base and separator, but no name |
| `a b` | Root `a`, with one trailing-input diagnostic covering `b` |

A missing operand at a comma, semicolon, statement starter, closing delimiter,
or EOF becomes a zero-width Error node without consuming that boundary. A mismatched closer belonging to an
enclosing construct is left for that construct; other mismatched closers are
diagnosed and consumed. Extra text inside grouping or indexing is skipped to a
matching closer or an enclosing boundary. At top level, remaining non-comment
tokens produce one trailing-input diagnostic; lexical issues and comments in
that trailing text are still retained.

Final diagnostics are ordered by source byte position, with lexical diagnostics
first when positions tie. Syntax diagnostics at the same position retain their
emission order.

### Warnings

Every diagnostic is an error except `DiagnosticKind::Lint`, whose severity comes from
`ParseOptions::lints`. Each `Lint` has a level: `Off`, `Warning` (the default), or `Error`.
`has_errors` ignores warnings. The parser reports one lint itself, `StatementAfterReturn`, once
for each action block with statements after a `ret`.

## Resource limits

`ParseOptions` sets limits with positive `NonZeroUsize` fields:

| Field | Default |
| --- | --- |
| `max_depth` | 256 nested expression levels |
| `max_nodes` | 100,000 shared expression, statement, and file-declaration nodes |
| `max_diagnostics` | 100 diagnostics |

The `lints` field, described above, isn't a limit.

A depth or node limit stops expression parsing and returns a valid Error root
with a structured limit diagnostic, subject to the diagnostic cap. File parsing
keeps previously completed declarations when a hard limit stops the parse.
The token buffer and comment collection remain complete; lexical validation still runs.
These limits do not bound tokenization or the retained source/token buffer.
Recursive expression parsing uses checked stack growth when needed. It can handle large custom depths without relying on the thread's
initial stack size; configured depth and node limits still apply. Growing stacks
uses additional memory.

If diagnostics exceed the cap, the result keeps the earliest source-ordered
issues plus one `Limit(Diagnostics)` diagnostic, within the configured total. It is a
warning if only warnings were omitted.
With a cap of one, truncation may be the only diagnostic. Diagnostic truncation
does not stop AST parsing.

## Deferred work

This AST is not a lossless concrete syntax tree. Whitespace can be recovered from
the source and token spans, and comments are retained, but incremental reparsing,
formatting/refactoring structures, and semantic highlighting remain future work.
EOF is retained as a token, not an expression node.
