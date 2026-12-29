# schematron-fake

Fake data for [Schematron](https://schematron-rust.github.io): XML documents
that satisfy a schema. The command line form is `schematron fake`, from the
`schematron` command. Library users can depend on this crate, or on
`schematron` with the `fake` feature.

A document is returned only if the validator accepts it. Schematron states
constraints, not a grammar, so this is a search: element and attribute names
come from the rule contexts and tests, and values are changed until no
assertion fails.

For `matches(@id, '^INV-[0-9]{4}$')`, the generator can suggest identifiers
such as `INV-0421`. A direct `matches()` assertion can also use patterns
and flags computed in the rule's context. The generator limits the work
it spends sampling a pattern and the length of each suggestion.

For `id(@ref)` and `key('parts', @ref)`, the search can copy a value from
the candidate's own indexes. It can fill both a missing reference and the
corresponding price in `@price = key('parts', @ref)/@price`. It can strip
constant text around a reference such as `concat('SKU-', @ref, '-EU')`.
A comparison with `document('catalog.xml')/catalog/@currency` can use a
value from the catalog the validator loaded. Generation changes only the
candidate.

Tests such as `text()[2] = ' and '` and `em/following-sibling::text()[1] = '!'`
can place text between or after child elements. Mixed content is written
without added indentation, including inside nested elements.

The search may fail for checksums, references with several unknown pieces
or long chains of dependent values. The error lists the assertions still
failing.
