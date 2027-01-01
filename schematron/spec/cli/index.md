# Command line interface

The binary is a thin shell over the library. It is built with `clap`, in the
`schematron-cli` crate.

```
schematron [OPTIONS] --schema <SCHEMA> [DOCUMENT]...
schematron fake [OPTIONS] --schema <SCHEMA>
```

A document named `fake` must be written `./fake`.

With no arguments at all, `schematron` prints what `--help` prints, to
standard output, and exits with code 0. With any argument and no `--schema`,
it is a usage error.

## Options

| Option | Description |
|---|---|
| `-s, --schema <PATH>` | Schematron schema file in UTF-8 or BOM-marked UTF-16. Required. |
| `[DOCUMENT]...` | XML documents to validate. `-` reads stdin. |
| `-p, --phase <NAME>` | Phase to run. `#ALL`, `#DEFAULT`, or a phase id. |
| `-f, --format <FMT>` | `text` (default), `svrl`, or `json` with the `serde` feature. `svrl` and `json` accept one document unless `--quiet` is given. |
| `-o, --output <PATH>` | Write the report here instead of stdout |
| `--flag <FLAG>` | Report only assertions with this flag. Repeatable. Assertions with no flag are left out; see [exit codes](#exit-codes) |
| `--max-failures <N>` | Stop after N failed assertions. N is at least 1; 0 is a usage error, refused with the arguments, before the schema or a document is read. With `--flag`, only failed assertions carrying one of those flags count. |
| `--max-report-size <MIB>` | The most one document's report may hold, in MiB; 256 when not given, and at least 1. A document over it gets no report, an error on standard error and exit code 3. See [limits](../conformance/index.md#limits) |
| `--parallel` | Evaluate patterns on separate threads; ignored when `--max-failures` is given, which keeps evaluation sequential. See [validation/](../validation/index.md) |
| `--stream` | Validate one repeating record at a time. Requires record-local rules and sequential evaluation. See [streaming limits](../streaming/index.md#limits). |
| `--svrl-findings-only` | Omit `fired-rule` events from SVRL and retain only rules with findings during validation |
| `--allow-unknown-query-binding` | Compile an unsupported binding (`xpath31` and later) anyway, best effort |
| `--list-phases` | Print the schema's phases and exit |
| `--explain` | Print the compiled schema: patterns, rules, contexts, tests |
| `--lint` | Check the schema for likely mistakes and exit; see [linting/](../linting/index.md) |
| `--portability` | Report constructs other Schematron processors treat differently, and exit |
| `-q, --quiet` | Suppress the report; use the exit code only |
| `-v, --verbose` | Show the test and rule behind each finding, and rules that fired without finding anything |

There is no network flag. The tool never fetches over the network; vendor the
included schema next to the one that includes it, or use the library with your
own `Resolver`.

## Fake data

`schematron fake` writes XML documents that satisfy a schema, through the
`schematron-fake` crate.

| Option | Description |
|---|---|
| `-s, --schema <PATH>` | Schema the documents must satisfy. Required. |
| `-p, --phase <NAME>` | Phase they must satisfy. `#ALL`, `#DEFAULT`, or a phase id. |
| `-n, --count <N>` | How many documents. At least one is required. More than one needs `--output-dir`. |
| `--seed <N>` | Repeat an earlier run exactly. Without it the seed is random, and is printed on stderr. |
| `-o, --output <PATH>` | Write the document here instead of stdout |
| `--output-dir <DIR>` | Write `fake-1.xml`, `fake-2.xml`, … into this directory, creating it and overwriting files of those names |
| `--allow-unknown-query-binding` | As for validation |

**Each run is different unless you give it a seed.** A run without `--seed` takes
a random one and, before it writes anything, says how to repeat itself, also when
it then finds no valid document:

```text
schematron: note: repeat this run with --seed 6011706257012083342
```

File output validates each candidate with the destination path as its base
URI, just as reading the file does. Standard output uses no base URI.
When a schema inspects the document URI, use the same path to repeat a run.

For a fixed schema, phase, destination and tool version, the same seed gives
the same documents byte for byte. A larger `--count` adds documents and
leaves the earlier ones as they were. The exception is a schema that reads the clock, as in
`xs:date(@due) > current-date()`: a document that was valid on one day may not be
valid on another, and then the seed gives a different one.

The guarantee is one-sided. **A document is written only if it has no failed
assertion** in the chosen phase. Not every satisfiable schema can be satisfied:
Schematron states constraints, not a grammar, so the generator searches.
Element and attribute names come from rule contexts and tests; values are
changed until nothing fails. When the search gives up, nothing is written for
that document, the failing assertions are listed, and the exit code is 1.
Documents already written by the same run remain. A value that makes an
expression raise, such as text in `xs:date(@d)`, is replaced like any other bad
value; exit code 3 is for a schema that does not compile and a phase it does not
have. Phase selection precedes the search. An unknown phase still exits 3
when a schema uses only wildcard contexts and names no element to generate.
A rule that matched no node is named in a note on stderr, and so is one
that never can, because an earlier rule in its pattern has the same context.
When a context occurs in multiple patterns, the note identifies the pattern.
The generator tracks coverage and resolves variables separately for each rule,
even when two rules have the same context text.

Each attempt validates its candidate once. If the search keeps that
candidate, it uses the findings and rule coverage from that same pass.
The document element can have at most 200 descendant elements in total,
including those added by repairs or by copying a subtree. The search
initially expands element shapes to six levels including the root.
A repair can follow a longer explicit path, within the same element limit.

The generator can place text before, between and after child elements.
It can target numbered text nodes such as `text()[2]`, the last text node
with `text()[last()]`, and adjacent text with `following-sibling::text()[1]`
or `preceding-sibling::text()[1]`. It adds no formatting whitespace inside
mixed content, including inside nested elements. Adjacent characters form
one text node, so two distinct text nodes need a separating child.

For `id(@ref)` the search can copy an existing `id` or `xml:id`. For
`key('parts', @ref)` it samples values indexed by the validator in the
candidate document, including keys with predicates, computed values and
sequences. A target must already exist. A reference may also be followed
by a path, as in `key('parts', @ref)/@price`.
For `@price = key('parts', @ref)/@price` the search can first fill an
unresolved reference and then copy the price from the matching part.
When `concat()` surrounds one writable reference with constant text,
the search removes that prefix and suffix from the indexed value. For
example, `key('parts', concat('SKU-', @ref))` can set `@ref` to `0421`
when the key contains `SKU-0421`.

The search can copy values from a comparison such as
`@currency = document('catalog.xml')/catalog/@currency`. It reuses the
documents and indexes from the candidate's validation, with the same base
URI and resolver. Repair never fetches a new URI or writes to an external
document. An external key value cannot satisfy a local reference.
Solving several unknown pieces of a reference or a checksum remains out
of reach.

For `matches(@id, '^INV-[0-9]{4}$')` the search can suggest values such
as `INV-0421`. It uses the validator's XPath regular expression syntax and
flags. Constants provide hints before the search starts. For a direct
`matches()` assertion, the search can also evaluate a computed pattern
or flags in the failing rule's context. It samples alternatives, character
classes and repetitions within fixed work and output limits. A large
minimum repetition may yield no suggestions. The validator still checks
the whole document.

Try the [parts example](../../examples/parts.sch) from the `schematron/`
directory with the CLI built from this checkout. The part code must match
`^SKU-[0-9]{4}$` and each order line must reference a part by that code.
The first command writes XML to standard output. The second checks the
same document with the validator.

```sh
schematron fake -s examples/parts.sch --seed 7 | schematron -s examples/parts.sch -
```

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Every document valid, no issues from `--lint` or `--portability`, or `fake` generated every requested document |
| 1 | At least one failed assertion, an issue from `--lint` or `--portability`, or `fake` could not satisfy the schema |
| 2 | Usage error — bad arguments, or output that could not be written |
| 3 | Schema error — the schema could not be compiled |
| 4 | Document error — an input document could not be parsed |

With several documents, one that cannot be read, or whose validation ends in an
error, does not stop the run. The error goes to standard error with the
document's path, the other documents are checked and reported, and the exit code
is the highest that applies: 4, then 3, then 2, then 1. A problem that every document
would meet, such as an unknown phase, stops the run at once. An earlier document error still takes precedence. When no document
could be checked, no report is written, and an existing `--output` file is left
as it was.

A report, listing or generated document that cannot be written, to a file or to
standard output, is reported on standard error and exits 2. The loss takes part
in the same order: it replaces a 0 or 1, and leaves a 3 or 4 from an earlier
document in place. Standard output that is a pipe nobody reads, or is open only
for reading, cannot be written.

**One limit: a standard output that is closed, as in `schematron … >&-`, is not
detected.** Before the program starts, the Rust runtime opens the null device on
a closed standard descriptor. Telling that apart from a redirection to
`/dev/null` would need `unsafe` code, which this project forbids. The output
is discarded and the exit code is that of the run, which can be 0.

Successful reports never affect the exit code by themselves. `--flag` filters
what is *reported*, and therefore also what is counted for the exit code, so
`--flag error` fails only on errors. Warnings are not shown: to see them too,
run again without `--flag`. **An assertion with no `@flag` is left out as well**,
although the text report labels it `error`, so `--flag error` can exit 0 when an
unflagged assertion fails. A note on standard error then says how many were left
out. In a schema used with `--flag`, give every assertion a flag.
The `--max-failures` cap counts the same filtered findings. A discarded
warning can never use it up before an error is reached, so a capped,
filtered run never exits 0 when its uncapped counterpart exits 1.

## Several documents

Text output labels each document's findings with its path, so one run can
check many documents. An SVRL or JSON report describes one document, and two
of them written back to back are not one XML or JSON document. So `--format
svrl` or `--format json` with more than one document is a usage error (exit
2) unless `--quiet` suppresses the report. Run once per document to get one
machine-readable report each.

## Text output

The first column is the finding's `@flag` when the schema sets one, and
otherwise `error` for a failed assertion or `report` for a successful report.

Run this from the `schematron/` directory. The default phase checks only
the invoice structure. The strict phase also checks the lines and total.

```console
$ schematron -s examples/invoice.sch -p strict examples/invoice-bad.xml

examples/invoice-bad.xml:
  error    /invoice[1]
           An invoice must have an id.
  error    /invoice[1]/line[1]
           Quantity must be positive, but is -2.
           - Quantity is the number of units ordered. It must be a positive number.
  error    /invoice[1]/line[2]
           A discount line must have a negative amount, but line has 5.00.
           - Amount is the line total in the invoice currency. Discounts are negative.
  warning  /invoice[1]
           Total is 99.00 but the lines plus tax come to 18.
  4 findings: 4 failed asserts, 0 reports
```

Lines beginning `-` are diagnostics. `--verbose` adds the `test:` and `rule:`
behind each finding, which is how you find out why a rule fired — or, when the
list of fired rules is empty, that none did.

## Examples

```sh
# Validate one document
schematron --schema rules.sch data.xml

# SVRL to a file, one phase only
schematron -s rules.sch -p strict -f svrl -o report.svrl data.xml

# Many documents; report and fail only on assertions flagged "error"
schematron -s rules.sch --flag error docs/*.xml

# Pipe from another tool
curl -s https://example.com/feed.xml | schematron -s feed.sch -

# Find out what a schema will actually do, before running it
schematron -s rules.sch --explain
schematron -s rules.sch --list-phases

# Check the schema itself for likely mistakes; no document needed
schematron -s rules.sch --lint

# Ask a different question: will this schema behave the same elsewhere?
schematron -s rules.sch --portability

# Find out why a schema appears to do nothing
schematron -s rules.sch --verbose --phase '#ALL' data.xml
```

## Diagnosing a schema that does nothing

Two causes account for nearly all of them, and the tool can tell them apart:

1. **A missing `ns` prefix.** XPath 1.0 has no default namespace, so every
   context fails to match and no rule ever fires. `--verbose` shows no fired
   rules at all.
2. **An earlier rule in the same pattern claimed the nodes.** `--explain`
   marks every rule after the first in a pattern with a reminder that it only
   sees nodes no earlier rule claimed.

`--lint` detects both automatically, and needs no document:

```sh
schematron -s rules.sch --lint
```
