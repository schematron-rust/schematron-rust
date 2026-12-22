# schematron-core

The logic of [`schematron`](https://crates.io/crates/schematron), a pure Rust
implementation of ISO/IEC 19757-3 Schematron: the XML parser, XPath engine,
compiler, validator, linter and SVRL output.

Depend on `schematron` instead unless you are building a crate that sits
underneath it, as `schematron-fake` and `schematron-cli` do. It re-exports
everything here under the same paths.

The [specification](https://github.com/schematron-rust/schematron-rust/tree/main/schematron/spec)
and [changelog](https://github.com/schematron-rust/schematron-rust/blob/main/schematron/CHANGELOG.md)
are kept with the `schematron` crate.
