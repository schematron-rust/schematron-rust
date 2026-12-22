# schematron-fake

Fake data for [Schematron](https://schematron-rust.github.io): XML documents
that satisfy a schema. The command line form is `schematron fake`, from the
`schematron` command. Library users can depend on this crate, or on
`schematron` with the `fake` feature.

A document is returned only if the validator accepts it. Schematron states
constraints, not a grammar, so this is a search: element and attribute names
come from the rule contexts and tests, and values are changed until no
assertion fails.

It does not solve every schema. Expect an error, listing the assertions still
failing, for constraints the search cannot reach by trial: regular expressions
in `matches()`, cross-references through `key()` or `id()`, checksums,
`document()`, and long chains of dependent values. Text is never mixed with
child elements.
