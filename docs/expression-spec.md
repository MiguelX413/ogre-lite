# Ogre Lite expression parser

How expressions are parsed, which nodes they become, and what happens after a mistake. See
[syntax](lite-syntax-design.md) for the language itself and [tokens](lexical-spec.md) for the
step before this one.

## Workspace and API

| Crate | Contains |
| --- | --- |
| `syntax` | Source spans, token kinds, lexical validity metadata, and lint levels |
| `tokenizer` | Borrowed token iteration; re-exports the shared token types |
| `ast` | Expression nodes, typed IDs, comments, and arena construction |
| `parser` | Pratt expression parsing, recovery, and structured diagnostics |
| `resolver` | What each name in a file refers to; see [name resolution](name-resolution.md) |
| `checker` | The type of every expression; see [type checking](type-checking.md) |
| `formatter` | The style of `ogre fmt`; see [formatting](formatting.md) |
| `ogre` | The `ogre` command |
| `demo` | A program that prints what the other crates make of some samples |

Four functions parse a single expression:

```text
parse_expression(source: &str) -> ParsedExpression<'_>
parse_expression_with_options(source: &str, options: ParseOptions) -> ParsedExpression<'_>
parse_tokens(source: &str, tokens: Vec<Token<'_>>) -> Result<ParsedExpression<'_>, TokenInputError>
parse_tokens_with_options(source: &str, tokens: Vec<Token<'_>>, options: ParseOptions)
    -> Result<ParsedExpression<'_>, TokenInputError>
```

The lifetimes are shortened here: the tokens and the result borrow from the source. The result
keeps the tokens it was given, so an editor can also use them for highlighting.

`ParsedExpression` has the methods `source`, `ast`, `root`, `tokens` and `diagnostics`. The
tokens include comments and EOF. `has_errors` tells whether any diagnostic is an error. There is
always a root, which is an `Error` node if the source is empty or can't be parsed.

### Token-input validation

Mistakes in the source are diagnostics. Tokens that don't fit the source are a
`TokenInputError`, with the reason and, if there is one, the index of the token. These must hold:

- Tokens are in order, don't overlap, and have the text and position that their span says.
- Only EOF is empty. It comes last, at the end of the source.
- There is only ASCII whitespace between tokens.
- The offsets of lexical issues are inside their token or at its end, on UTF-8 boundaries.
- No token starts or ends in the middle of a CRLF.

The kinds of the tokens aren't checked, so a keyword passed as an operator goes unnoticed.

`Parser` does the same with a builder, for expressions and
[files](lite-syntax-design.md#ast-and-public-api).

## Arena and source data

`Ast` keeps expressions in a vector, and an `ExprId` is an index into it. An ID only means
something in the `Ast` it came from. `get` looks one up, and `iter` goes over all of them.

`AstBuilder` makes an `Ast`. Children have to be added before their parent, so there can't be
cycles. The builder checks byte spans, text and children, but trusts the line and column numbers.

Every expression has a `Span`, and so do its operators, dots and names. Group, Tuple, Unit, Block
and Index nodes have the spans of their brackets, where `None` means that the closing one is
missing. A Block written `@{ … }` has the span of its `@`.

The kinds of nodes are `Error`, `Name`, `Operator`, `Literal`, `Unit`, `Group`, `Tuple`,
`Closure`, `Match`, `Discard`, `Typed`, `Named`, `Compound`, `Arrow`, `ForAll`, `Is`, `Where`,
`Universe`, `Block`, `If`, `Unary`, `Binary`, `CompareChain`, `Call`, `Member`, `Associated` and
`Index`. A Call has its callee and the Unit, Group or Tuple that it passes. Names and literals
keep their text as written, with any lexical issues. Statements are in an arena of their own.

`Ast::comments` has every comment, in order. The parser otherwise ignores them.

## Grammar and precedence

What is in parentheses decides the node:

| Source | Node |
| --- | --- |
| `()` | Unit |
| `(+)` | Operator |
| `(a)` | Group |
| `(x: A)`, `(x := a)` | Group around a Typed or Named node |
| `(a, b)`, `(a, b,)` | Tuple |
| `(a,)` | An error |

Tuples stay nested: `((a, b), c)` has two elements.

Calls, members and indices go from left to right and work on any expression, as in
`f(x).field[i](y)` or `(a + b)(x)`.

- A call passes one argument. `f(x)(y)` calls `f` and then its result, `f()` passes unit, and
  `f(a, b)` and `f((a, b))` both pass a tuple. `f x` isn't a call.
- The `(` or `[` must touch what it applies to. `f (x)` is parsed as a call but
  diagnosed. After a `}`, a separate `(` or `[` starts another expression instead,
  so `{ a } (b)` contains two.
- `value.name` is a Member and `Type::name` an Associated node. A position can take the
  name's place, as in `pair.0` or `Either::0`: decimal digits without underscores or
  leading zeros. Keywords and `_` are unsupported.
- An index is exactly one expression. It is parsed, but has no meaning yet.

From tightest to loosest:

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
`2 ** -3` is allowed, and `a + b << c` is `(a + b) << c`.

[Closures](lite-syntax-design.md#closures-calls-and-currying), `∀T. body` and
[`if … then`](lite-syntax-design.md#conditionals) can start wherever an operand can, and take
everything that follows. So `a >>= x => b >>= y => c` nests. Before `=>`, `-1` is one operand.

The dot after a condition, as in `∀T where T is Num. body`, needs a space or a comment after it.
Without one it reads a member, as in `∀(p: Point) where p.x > 0. body`.

Every comparison is a CompareChain, even a single one: a first operand, then an operator and an
operand for each link. `a < b < c` is one chain, but `a < b == c` compares `(a < b)` with `c`.
`T is Num` is an Is node and never part of a chain, and there is no `(is)`.

`<-` isn't a token. After `let`, the parser looks for a `<` that touches a `-`.

`∃`, `++`, `--`, `+%`, `+|` and the like are tokens without a meaning so far. `++x` is an error,
not two `+`.

## Diagnostics and recovery

A diagnostic has a `Severity`, a `DiagnosticKind`, a span, and sometimes details with spans of
their own. A malformed token gives one diagnostic with all its issues, wherever it is. If it's
also in the wrong place, that is a second one.

The parser doesn't decode literals. It keeps malformed ones as they are, and malformed names too.

After a mistake it keeps as much as it can:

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

A missing operand becomes an empty Error node. A closing bracket that belongs to something
further out is left for it, and any other is reported and skipped. So is extra text in
parentheses or an index.

Diagnostics are in source order. At the same position, those about tokens come first.

### Warnings

Every diagnostic is an error except `DiagnosticKind::Lint`, whose severity comes from
`ParseOptions::lints`. Each `Lint` has a level: `Off`, `Warning` (the default), or `Error`.
`has_errors` ignores warnings. The parser reports one lint itself, `StatementAfterReturn`, once
for each action block with statements after a `ret`.

## Resource limits

`ParseOptions` has these limits:

| Field | Default |
| --- | --- |
| `max_depth` | 256 nested expression levels |
| `max_nodes` | 100,000 shared expression, statement, and file-declaration nodes |
| `max_diagnostics` | 100 diagnostics |

Too much depth or too many nodes is reported and stops the parser. The root is then an Error
node, and a file keeps the declarations that were finished. Tokens and comments are complete
either way, since the limits don't apply to them.

`max_depth` can be set high without overflowing the stack. The parser allocates more when it runs
low.

Too many diagnostics don't stop the parser. The first ones are kept, and the last one becomes
`Limit(Diagnostics)`. It's a warning if only warnings were left out.
