# Ogre lexical specification, v1

The tokenizer recognizes source syntax. It does not convert numbers, check
numeric overflow, apply unary operators, decode escapes, normalize names, or
validate the decoded length of character literals.

## Token stream and source positions

`split_tokens(&str)` yields `Token` directly. Each token contains a borrowed
`lexeme`, a `TokenType`, and a `Span`. Malformed source remains in the stream;
consumers inspect the token kind and its validity metadata to produce diagnostics.

Spans have two exclusive-end ranges:

- `byte_start` and `byte_end` are absolute UTF-8 byte offsets into the original source.
- `start` and `end` are zero-based line/column positions. Columns count Unicode
  scalar values, not UTF-8 bytes or display cells. Tabs count as one column.

LF, CRLF, and a lone CR each advance one line and reset the column to zero. CRLF
counts as one line break. Original bytes, including line endings, are preserved.

Whitespace outside literals and comments is skipped. The accepted whitespace
characters are space, horizontal tab, vertical tab, form feed, CR, and LF.
Other Unicode whitespace is not skipped.

One `Eof` token is emitted at the physical end of the source, including for empty
or whitespace-only input. Its lexeme is the empty slice at the source end and its
span is zero-width. Subsequent calls return `None` permanently.

## Identifiers and keywords

Identifier candidates match `[A-Za-z_][A-Za-z0-9_]*`.

- Candidates starting with an uppercase ASCII letter are `ProperIdent`. Their
  first underscore, if any, is recorded in `underscore`.
- Other candidates are `Ident`. Their first uppercase ASCII letter, if any, is
  recorded in `uppercase`.
- A standalone `_` is `Punct::Underscore`. Names such as `_x` and `__` remain
  ordinary identifiers. Numeric underscore restrictions do not apply to names.

The recorded positions are byte offsets relative to the lexeme. Names keep their
exact source spelling. Identifier equivalence belongs to later name resolution.

These exact lowercase spellings are keywords:

```text
if then else match loop let const type class ret where is
claim cardinality bytes bits instance
```

`forall` is another spelling of the `∀` punctuation token, so it can't be a name.

## Universes

One or more `$` form a `Universe` token: `$` is the type of ordinary types, `$$`
the type of `$`, and so on. The number of `$` is the lexeme's length.

`$` followed directly by a letter, digit, or underscore forms a `UniverseIdent`,
such as `$Wrapper`. The name after the last `$` should start with an uppercase
letter and contain no underscores. `lowercase` records the first character if it
is a lowercase letter or digit, and `underscore` records the first underscore.

## Numbers

Numbers use `Literal::Int { base, issues }` or `Literal::Float { base, issues }`.
`Base` is `Binary`, `Octal`, `Decimal`, or `Hexadecimal`. Only decimal float
syntax is supported in v1. These are lexical categories, not runtime numeric
types: `1e6` is float-form syntax even though its mathematical value is integral.

Valid numeric forms are described by:

```text
decimal_digits = digit ("_"? digit)*
exponent       = ("e" | "E") ("+" | "-")? decimal_digits
integer        = decimal_digits
               | ("0b" | "0B") binary_digits
               | ("0o" | "0O") octal_digits
               | ("0x" | "0X") hexadecimal_digits
float          = decimal_digits "." decimal_digits exponent?
               | decimal_digits exponent
```

Each radix digit sequence contains at least one digit, optionally separated by
single underscores. Binary digits are `0`–`1`, octal digits `0`–`7`, decimal
digits `0`–`9`, and hexadecimal digits `0`–`9`, `a`–`f`, or `A`–`F`.
Leading zeros are permitted. Prefix case and hexadecimal digit case are preserved.

An underscore is valid only between two valid digits in the same digit sequence.
It cannot border a prefix, decimal point, exponent marker/sign, or literal end.
Consecutive underscores are invalid.

Leading signs are operators. An optional sign immediately after an exponent
marker belongs to the numeric token:

| Source | Token boundaries |
| --- | --- |
| `-1e-3` | `-`, `1e-3` |
| `+0Xff` | `+`, `0Xff` |
| `1e++2` | flagged `1e+`, `+`, `2` |
| `0x1e+2` | `0x1e`, `+`, `2` |
| `.5` | `.`, `5` |
| `1.` | `1`, `.` |
| `1.e3` | `1`, `.`, identifier `e3` |
| `123.count_ones` | `123`, `.`, identifier `count_ones` |
| `1._field` | `1`, `.`, identifier `_field` |

Directly after `.` or `::`, a number has no decimal point or exponent, so
`nested.0.1` is `nested`, `.`, `0`, `.`, `1`. A space in between makes `0.1` a float.

The tokenizer retains malformed numeric candidates to report their issues.
ASCII letters, digits, and underscores attached to a number stay in its token.
A decimal point is included only when followed by a decimal digit, possibly
preceded by underscores that will be flagged. Only the first exponent marker at
the end of the mantissa can introduce an exponent sign. Other operators,
delimiters, whitespace, and non-ASCII text end the numeric token.

For example, `42u32` and `0b102foo` are each one flagged token; suffixes are not
supported. `12é` becomes integer `12` followed by unknown text `é`. `1._2` is
one float-form token with an invalid underscore, while `1._field` retains member
access boundaries. Hexadecimal float syntax is not recognized: `0x1.2` becomes
`0x1`, `.`, `2`.

`NumericIssues` records independent `Option<usize>` fields. `None` means no issue;
`Some(offset)` records the first location for that category, relative to the token:

| Field | Meaning |
| --- | --- |
| `empty_digits` | No valid digit occurs in the integer digit body. The offset is at that body's end. |
| `empty_exponent` | An exponent marker is present but its body contains no valid decimal digit. The offset is at that body's end. |
| `invalid_digit` | First invalid digit or attached ASCII identifier character in a digit body. |
| `invalid_underscore` | First underscore that does not separate two valid digits. |

Thus `0b2` records both `empty_digits = Some(3)` and `invalid_digit = Some(2)`.
`0b___` also records missing digits, plus `invalid_underscore = Some(2)`.
`1efoo` records `empty_exponent = Some(5)` and `invalid_digit = Some(2)`.
Offsets can equal the token length to mark where missing text was expected.
Numeric issues do not consume following operators or delimiters.

## Quoted literals

Double quotes delimit strings and single quotes delimit characters. Lexemes
include their delimiters and all escape spellings. A backslash shields the next
Unicode scalar value from acting as a closing quote; escape spelling is not
validated by tokenization.

Strings may contain literal line breaks. Character literals may not, even when a
backslash precedes the line break. A character token stops before the break and
records both `unterminated` and `line_break` at that byte offset. The break is
subsequently skipped as whitespace, allowing tokenization to resume on the next line.

At physical EOF, an unclosed string or character token covers the remaining
source and records `unterminated` at its lexeme length. It is followed by `Eof`.
Closed literals have `unterminated = None`; closed characters also have
`line_break = None`.

Closed literals such as `"\q"`, `'\q'`, `''`, and `'ab'` have no lexical issue.
Later literal processing validates escape spellings and requires characters to
decode to exactly one Unicode scalar value. The separate `parse_escapes` helper
is available for explicit use; the tokenizer never calls it. Raw strings and
numeric/string suffixes have no special syntax in v1.

## Comments

Comments are emitted as borrowed tokens, including their markers and trailing spaces.

- `//` and `#` start line comments outside quoted literals or another comment.
  They end before LF, CRLF, or CR. Quotes and block-comment markers within a line
  comment are ordinary text.
- Any line comment starting `///`, including `////`, has `doc = true`.
  `//!`, `#`, and `##` comments have `doc = false`.
- `/*` starts a block comment. Block comments nest; `/*` opens another level and
  `*/` closes one. Quotes, backslashes, `#`, and `//` do not shield these markers.
- An outer block opening beginning `/**` sets `doc = true`, including `/**/` and
  `/***/`. Inner comment openings do not change the outer token's documentation kind.
- A closed block has `unterminated = None`. An unclosed block covers the remaining
  source, records `unterminated` at its lexeme length, and is followed by `Eof`.

A `#!` line is an ordinary `#` comment wherever it appears; there is no special
shebang processing. A stray `*/` outside a comment is `*` followed by `/`.

## Operators and delimiters

The longest recognized punctuation spelling wins, with comment openings taking
precedence over `/`. Existing punctuation spellings are:

```text
:= ++ -- + - * / ** % ^ ! & | && || << >> = == != > < >= <=
@ _ . , ; : :: -> => ~ +% +| -% -| *% *| <<| >>= ∀ ∃ × ⨿
```

`×` can also be written `><`, and `⨿` can be written `<+>`.

Unicode aliases are `≔` for `:=`, `≠` for `!=`, `≥` for `>=`, `≤` for `<=`, `∨` for `||`,
`∧` for `&&`, and `¬` or `不` for `!`. `不` always separates tokens, so `a不b`
is identifier `a`, Not, identifier `b`.

Braces, brackets, and parentheses are separate delimiter tokens. `**` is the
exponentiation spelling; precedence, associativity, and operator semantics belong
to the parser and later stages. `^` remains a distinct token.

## Unknown text

Characters that match no token rule form `Unknown` tokens. Adjacent unrecognized
characters are grouped until whitespace or a recognized token start occurs.
Unsupported Unicode text can appear freely within strings and comments, but
cannot form identifiers. A UTF-8 BOM receives no special handling and is unknown
text outside literals/comments.
