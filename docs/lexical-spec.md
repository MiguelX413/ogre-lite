# Tokens

The tokenizer only splits the source. It doesn't compute the value of a number, decode escapes, or
check that a character literal has one character.

## Tokens and positions

`split_tokens(&str)` returns an iterator of `Token`s. Each has a `lexeme`, which is its text in
the source, a `TokenType` and a `Span`. The tokenizer doesn't report mistakes: a malformed token
says what is wrong with it, and the parser reports that.

A span says where a token starts and ends, in two ways:

- `byte_start` and `byte_end` are byte offsets.
- `start` and `end` are lines and columns, counted from 0. A column is a Unicode scalar value, so
  a tab is one column.

The end isn't part of the token. LF, CRLF and a lone CR each end a line.

Spaces, tabs, vertical tabs, form feeds, CR and LF between tokens are skipped. Other Unicode
whitespace isn't.

The last token is an empty `Eof` at the end of the source, even if the source is empty.

## Identifiers and keywords

A name matches `[A-Za-z_][A-Za-z0-9_]*`.

- Those that start with an uppercase letter are `ProperIdent`. Their
  first underscore, if any, is recorded in `underscore`.
- The others are `Ident`. Their first uppercase letter, if any, is
  recorded in `uppercase`.
- `_` alone is `Punct::Underscore`, but `_x` and `__` are names.

These positions are byte offsets from the start of the token.

The keywords are:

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
`Base` is `Binary`, `Octal`, `Decimal`, or `Hexadecimal`. Floats are always decimal. `1e6` is a
float, although its value is a whole number.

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

The digits of the other bases work like `decimal_digits`. Leading zeros are fine. There can be one
underscore between two digits, and nowhere else.

A sign before a number is an operator. A sign right after the `e` is part of the number:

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

ASCII letters, digits and underscores that touch a number are part of its token, even if they make
it malformed. There are no suffixes, so `42u32` and `0b102foo` are each one malformed token. `12é`
is `12` and the unknown text `é`.

A decimal point is part of the number if a digit follows, with or without underscores before it.
So `1._2` is one malformed float, while `1._field` reads a member. `0x1.2` is `0x1`, `.`, `2`.

`NumericIssues` has a field for each thing that can be wrong, with the offset of the first place
in the token, or `None`:

| Field | Meaning |
| --- | --- |
| `empty_digits` | There is no valid digit before the point or exponent. The offset is where the digits should have ended. |
| `empty_exponent` | There is no valid digit after the `e`. The offset is where they should have ended. |
| `invalid_digit` | A digit or letter that doesn't belong there |
| `invalid_underscore` | An underscore that isn't between two digits |

Thus `0b2` records both `empty_digits = Some(3)` and `invalid_digit = Some(2)`.
`0b___` also records missing digits, plus `invalid_underscore = Some(2)`.
`1efoo` records `empty_exponent = Some(5)` and `invalid_digit = Some(2)`.
An offset can be at the end of the token, where something is missing.

## Quoted literals

Strings are in double quotes and characters in single quotes. A quote after a backslash doesn't
end the literal. The token includes the quotes, with escapes as they were written.

A string can contain line breaks, but a character can't, even after a backslash. The token of an
unclosed character ends before the line break, with that offset in both `unterminated` and
`line_break`. The next line is read as usual.

A string or character that is still open at the end of the source goes up to there, with its
length in `unterminated`.

`"\q"`, `''` and `'ab'` are fine for the tokenizer, since it doesn't look at escapes or lengths.
`parse_escapes` decodes them separately. There are no raw strings.

## Comments

Comments are tokens too, including their markers and any spaces at the end.

- `//` and `#` start line comments outside quoted literals or another comment.
  They end before the line break. Nothing inside them is special.
- Any line comment starting `///`, including `////`, has `doc = true`.
  `//!`, `#`, and `##` comments have `doc = false`.
- `/*` starts a block comment and `*/` ends it. They nest, and these markers count even inside
  quotes or after `//`.
- A block comment that starts with `/**` has `doc = true`, including `/**/` and `/***/`. Comments
  inside it make no difference.
- An unclosed block comment goes up to the end of the source, with its length in `unterminated`.

A `#!` line is just a `#` comment. A `*/` outside a comment is `*` and `/`.

## Operators and brackets

The longest one that fits is used, and `//` and `/*` start comments. These are all of them:

```text
:= ++ -- + - * / ** % ^ ! & | && || << >> = == != > < >= <=
@ _ . , ; : :: -> => ~ +% +| -% -| *% *| <<| >>= ∀ ∃ × ⨿
```

`×` can also be written `><`, and `⨿` can be written `<+>`.

Unicode aliases are `≔` for `:=`, `≠` for `!=`, `≥` for `>=`, `≤` for `<=`, `∨` for `||`,
`∧` for `&&`, and `¬` or `不` for `!`. `a不b` is `a`, `!`, `b`.

Each brace, bracket and parenthesis is a token of its own.

## Unknown text

Anything else is an `Unknown` token, which goes on until whitespace or something that can start a
token. Strings and comments can contain any Unicode text, but names can't. A UTF-8 byte order mark
is unknown text.
