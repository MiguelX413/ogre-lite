# Ogre Lite

Ogre Lite is an experimental programming language. The idea is kinda Haskell that looks like Rust:
pure functions, type classes and monads, with braces and semicolons, but also impure things like
procedures and mutation if one so wishes!

```ogre
const add: U24 -> U24 -> U24 := x => y => x + y;
const add_two: U24 -> U24 := add(2);

const or_zero: Option(U24) -> U24 := match {
    Option::none() => 0,
    Option::some(n) => n,
};
```

So far there is a parser, name resolution, a formatter and most of a type checker. Programs
can't be compiled or run yet.

[`examples`](examples) shows the language: [`pure.ogre`](examples/pure.ogre) has types, functions and
classes, [`actions.ogre`](examples/actions.ogre) has input and output, and
[`foreign.ogre`](examples/foreign.ogre) calls functions written in C.

## Usage

Check a file for mistakes:

```sh
cargo run --locked --package ogre -- check file.ogre
```

Format a file, or only list the ones that need it:

```sh
cargo run --locked --package ogre -- fmt file.ogre
cargo run --locked --package ogre -- fmt --check file.ogre
```

Print the tokens, syntax tree and names of some samples:

```sh
cargo run --locked --package demo
```

Run the same checks as CI:

```sh
cargo fmt --all -- --check
cargo run --locked --package ogre -- fmt --check resolver examples
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
```

## Documentation

- [Syntax](docs/lite-syntax-design.md), with [examples](docs/lite-syntax-examples.md)
- [Semantics](docs/semantics.md): what everything means
- [Type checking](docs/type-checking.md): what is checked, and what isn't yet
- [Name resolution](docs/name-resolution.md)
- [Formatting](docs/formatting.md): the style of `ogre fmt`
- [Editors](docs/editors.md): colours and the language server
- [Tokens](docs/lexical-spec.md) and the [expression parser](docs/expression-spec.md)

## License

[AGPL-3.0-only](LICENSE)
