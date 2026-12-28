# Ogre

Ogre is an experimental programming language implementation. The workspace
currently contains a zero-copy tokenizer and a demo that prints its token stream.
Parsing, type checking, and code generation are not implemented yet.

The [lexical specification](docs/lexical-spec.md) defines identifiers, literals,
comments, source positions, validity metadata, and recovery behavior.

Run the examples:

```sh
cargo run --locked --package demo
```

Run the same checks as CI:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
```

Licensed under [AGPL-3.0-only](LICENSE).
