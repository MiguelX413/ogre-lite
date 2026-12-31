# Ogre Lite

Ogre Lite is an experimental programming language implementation. The workspace
contains a zero-copy tokenizer, immutable expression and statement arenas, a
recoverable parser for expressions and files, name resolution, a formatter, and the start
of type checking. Closure conversion and code generation are not implemented yet.

The [lexical specification](docs/lexical-spec.md) defines identifiers, literals,
comments, source positions, validity metadata, and recovery behavior. The
[expression specification](docs/expression-spec.md) covers the AST, precedence,
expression APIs, diagnostics, and recovery. The
[Lite syntax specification](docs/lite-syntax-design.md) covers declarations,
closures, types, classes, blocks, returns, and file parsing. The
[semantics](docs/semantics.md) describe what each form means, and
[name resolution](docs/name-resolution.md) describes scopes.
[Type checking](docs/type-checking.md) describes which types are checked and how they
are worked out. [Formatting](docs/formatting.md) describes the style of `ogre fmt`. The
main program in the [example catalog](docs/lite-syntax-examples.md) is parsed by the
tests. The demo prints tokens, declarations, and syntax arenas; it does not execute Ogre Lite
programs.

For example, this source parses as a file:

```ogre
const Bool := U1;
const true: Bool := 1;
const add: U24 -> U24 -> U24 := x => y => x + y;
const add_two: U24 -> U24 := add(2);
```

Report problems with the syntax, names and types in Ogre files:

```sh
cargo run --locked --package ogre -- check file.ogre
```

Format Ogre files in place, or only list the ones that aren't formatted:

```sh
cargo run --locked --package ogre -- fmt file.ogre
cargo run --locked --package ogre -- fmt --check file.ogre
```

Run the examples:

```sh
cargo run --locked --package demo
```

Run the same checks as CI:

```sh
cargo fmt --all -- --check
cargo run --locked --package ogre -- fmt --check resolver
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
```

Licensed under [AGPL-3.0-only](LICENSE).
