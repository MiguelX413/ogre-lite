# Formatting

`ogre fmt` writes every file in one style, without settings. It changes only whitespace and
the commas that end lists. Parentheses stay even when they change nothing, and equivalent
spellings such as `forall` and `∀` stay as written.

The formatter parses its own result and compares it with the source. If the program or a
comment isn't the same, it reports an error instead of writing the file. It also leaves files
with syntax errors alone.

## Lines

Indents are four spaces. Code that fits in 100 columns is joined into one line, even if the
source splits it. Comments don't count, because they are never split.

A body after `:=`, `<-`, `=>`, `then` or `else` that doesn't fit moves to the next line. Only
if it doesn't fit there either are its parts split:

```ogre
const compose_three: (U24 -> U24) -> (U24 -> U24) -> (U24 -> U24) -> U24 -> U24 :=
    f => g => h => x => f(g(h(x)));
```

Blocks and `match` start on the current line instead. So do closures, tuples and calls that
end with one of these, unless they fit whole on the next line.

There is a space on both sides of an operator between two values, so `n -2` becomes `n - 2`. In
front of a number, `-` keeps its space or stays without one, since [`- 2` and `-2`
differ](lite-syntax-design.md#integers).

When operators are split, each one starts a line. Operators of the same precedence are split
together, and so are the arrows of a function type:

```ogre
class Monad: ($ -> $) -> $ := M =>
    (pure: ∀A. A -> M(A))
    × ((>>=): ∀A. ∀B. M(A) -> (A -> M(B)) -> M(B))
    × ((>>): ∀A. ∀B. M(A) -> M(B) -> M(B));
```

A split list has a line for each part and a comma after the last one. A split `if` starts a
line with each `else`, except after `}`.

Some code is always split:

- a block with statements, or with a comment that ends a line;
- `match`, with a line for each closure;
- an `if` with an `else if`, with a line for each branch;
- the body of an `instance`, with a line for each operation.

## Blank lines and comments

Blank lines are kept between declarations, statements, and the parts of a split list. At most
two in a row are kept between declarations, and one elsewhere. There are none at the start or
end of a block or file.

A comment stays where it is: on its own line, after code, or between two tokens. A comment
that ends a line of code has four spaces before it, and isn't lined up with its neighbours:

```ogre
const limit: U24 := 100;    # the most we accept
const Word := U(24);    # another way to write U24
```

Text inside comments and strings doesn't change, except for spaces at the end of a line
comment. Every line ends with a line feed, even if the source used `\r\n`.
