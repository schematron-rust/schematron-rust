# Conformance and limits

What this crate does and does not implement, stated plainly, so that nobody
has to discover a gap by hitting it in production.

## Query language bindings

| `queryBinding` | Support |
|---|---|
| absent | Yes — XPath 1.0, the standard's default |
| `xslt` | Yes — XPath 1.0 plus `document()` and `current()` |
| `xpath` | Yes — XPath 1.0 |
| `xslt2`, `xpath2` | Partly — phases 1 through 9 of the subset in [xpath2/](../xpath2/index.md) |
| `xslt3`, `xpath3` | Partly — phases 1 through 4 of the subset in [xpath3/](../xpath3/index.md), plus `let` |
| `xpath31`, `xslt31` | No — rejected, unless `allow_unknown_query_binding` |

**Read [xpath2/](../xpath2/index.md) before declaring `xslt2`.** The subset covers
the function library, conditionals, sequences (`for`, `some`, `every`,
ranges), date and time types, value comparisons (`eq`/`ne`/`lt`/…), durations,
node comparisons, an implicit timezone, the type operators (`instance of`,
`cast as`, `castable as`, `treat as`), the numeric type hierarchy
(`xs:integer`/`xs:decimal`/`xs:float`/`xs:double`), `deep-equal()`,
`resolve-uri()`, and the `adjust-*-to-timezone()` family; everything outside
it is a hard error naming the construct. But expressions still evaluate on
the XPath 1.0 engine, so the handful of places where the two languages
genuinely disagree — chiefly, where XPath 2.0 raises a type error and XPath
1.0 yields `NaN` — follow 1.0. That document lists them.

**Read [xpath3/](../xpath3/index.md) before declaring `xslt3`.** Phase 1
covers function items — inline function expressions, named function
references, dynamic calls — and `for-each()`, the one function that needed
them. Phase 2 adds the arrow operator `=>` and string concatenation `||`.
Phase 3 finishes the higher-order sequence function library (`filter`,
`fold-left`, `fold-right`, `for-each-pair`) and adds function-item
introspection (`function-lookup`, `function-arity`, `function-name`).
Phase 4 adds the simple map operator `!`, and alongside it — found while
writing phase 4's own documentation, not part of any phase's original plan
— the `let` expression and EQNames (`Q{uri}local`, scoped to node name
tests: `Q{uri}local`, `@Q{uri}local`, and similar; not variable names,
type names, or function references). Everything XPath 1.0 and 2.0
implement is available too, at exactly their own semantics. Maps and
arrays (XPath 3.1) are not implemented; union types were never actually a
3.0 gap to begin with — see [spec/xpath3/](../xpath3/index.md#union-types-are-not-a-gap).

XPath 3.1 adds more than this crate implements, so it stays refused:
accepting it would overclaim. `allow_unknown_query_binding` compiles such a
schema anyway, treating it as XPath 1.0 — it does **not** grant the XPath 2.0
or 3.0 subsets, so a 2.0 or 3.0 construct in a forced 3.1 schema is still an
error.

Practically, under an XPath 1.0 binding, expressions like `current-date()`,
`if/then/else`, `for $x in ...`, `castable as`, and `matches()` are not
available; under an XPath 2.0 binding, all of them are. The error message
names the construct and says that it belongs to XPath 2.0, rather than merely
reporting an unknown function.

## Schematron elements

| Element | Status |
|---|---|
| `schema`, `pattern`, `rule`, `assert`, `report` | Full |
| `ns`, `let`, `phase`, `active`, `include`, `extends` | Full |
| `diagnostics`, `diagnostic` | Full |
| `properties`, `property` | Full |
| `key` | Full, as a **non-ISO extension** — see [keys/](../keys/index.md) |
| Streaming validation (`--stream`) | Non-ISO extension for record-local rules. Callers must check wrapper and cross-record dependencies. See [streaming limits](../streaming/index.md#limits). |
| `param`, abstract patterns (`abstract`, `is-a`) | Full |
| abstract rules (`rule/@abstract` + `extends`) | Full |
| `title`, `p`, `emph`, `span`, `dir` | Full |
| `value-of`, `name` | Full |
| `extends rule="ID"` | Full, including transitive extension |
| `extends href="URI"` | Full, including fragment identifiers |
| `include`/`extends` `href="U#id"` | Full — `@id` or `@xml:id`, no DTD needed |
| XPath `document(uri)` | Full, including cross-document node-sets — see [xpath/](../xpath/index.md) |
| XPath `document(uri, base)` | Full — the URI resolves against the base URI of the second argument's first node |
| `pattern/@documents` | Full; the expression's context node is the **root node**, per the ISO XSLT skeleton, so write `catalog/ref/@href`, not `ref/@href` |
| `schema/@defaultPhase`, `#ALL`, `#DEFAULT` | Full |
| `@flag`, `@role`, `@subject`, `@see`, `@icon`, `@fpi` | Full |
| `@xml:lang`, `@xml:space` | Parsed and carried; no processor behaviour |

## Schematron 1.5 compatibility

The legacy namespace `http://www.ascc.net/xml/schematron` is accepted, so a
1.5-era schema whose vocabulary is otherwise ISO-compatible compiles and runs
unchanged.

`<sch:key>` **is** implemented, together with the `key()` function — as an
extension, because ISO/IEC 19757-3 dropped the element while leaving no other
way to declare a key. See [keys/](../keys/index.md), which states the portability
trade. 1.5's `pattern/@name` is not mapped onto `title`; use ISO spellings.

## XML support

Supported: namespaces, all seven node kinds, CDATA, comments, processing
instructions, predefined and numeric entities, UTF-8 and UTF-16 — the last of
these under `Document::from_bytes` and ordinary validation only. Streaming
validation (`--stream`) requires UTF-8: detecting a UTF-16 byte-order mark
would mean buffering the start of the input specially, for a case real batch
files essentially never have. See [streaming/](../streaming/index.md).

Not supported, by design:

- **External entity resolution.** Never performed. This makes XXE structurally
  impossible rather than merely disabled.
- **DTD-defined entities.** A `<!DOCTYPE>` declaration is skipped; a reference
  to an entity it declares is an error rather than a silent empty expansion.
- **DTD validation and defaulted attributes.** Out of scope; use a validating
  parser first if you need them.
- **`xml:id`.** The XPath `id()` function needs a DTD or schema to know which
  attributes are of type ID. With no DTD processing, `id()` matches `@xml:id`
  and attributes named `id`, which is what every other DTD-less processor does.

## Numeric behaviour

XPath 1.0 numbers are IEEE 754 doubles, and the crate uses `f64` directly, so
under an XPath 1.0 binding `0.1 + 0.2 != 0.3` here exactly as it does in every
other conformant engine. Under XPath 2.0 and 3.0, `xs:integer` and
`xs:decimal` are exact, so `0.1 + 0.2 = 0.3`; see "Exact decimal arithmetic"
in [xpath2/](../xpath2/index.md).
Number-to-string conversion follows XPath 1.0's format, not Rust's `Display`.

## Limits

| Limit | Value | Why |
|---|---|---|
| Include depth | 64, configurable | Cycles and expansion blow-up |
| Expanded schema XML nodes (`include` / `extends href`) | 100,000 | DAG expansion blow-up across branching includes |
| `extends` chain depth | 64 | Cycles and expansion blow-up |
| Expanded rule items (`extends rule`) | 100,000 | DAG expansion blow-up across branching abstract rules |
| XPath sub-expression nesting | 32 | Stack exhaustion on hostile input. The length of a chain of one operator (`a + b + c …`, `a or b or …`) is not nested depth and is not limited; a chain counts a constant number of levels plus the nesting inside its operands |
| XPath 3.0 inline function call depth | 64 | Stack exhaustion from recursive closures |
| A single `to` range or materialised sequence | 1,000,000 items | Sequences and ranges are materialised in memory |
| Nested ranges, `for`/`some`/`every`, and closures together | 10,000,000 items | Each may be within the limit while the product is not: three ranges of 999 ask for close to a billion |
| XPath string-building result (`concat`, `\|\|`, `string-join`, `replace`) | 16 MiB | Prevents geometric string-doubling memory exhaustion |
| String bytes one expression places into sequences | 128 MiB | A sequence of many large strings is within both limits above |
| XPath work in one pattern over one document | 100,000,000 items, plus 10,000 per node | The 10,000,000 above restarts for each context node |
| XML element nesting | 1024 | Stack exhaustion on hostile input |
| XML namespace nodes | 1,000,000, plus one per byte of the document | Declarations times elements, from a short document |
| Include, `@documents`, and `document()` fetches | Resolver-controlled | Disk and network access is opt-in, never implicit |
| `document()` loading passes | 8 | A schema deriving each URI from the document it just loaded |

**String bytes** are counted each time a string is placed into a sequence, so a
string kept by two nested constructs counts twice. A fold carries only its
accumulator from step to step, and only that step's strings count against it.

**Pattern work** counts the items of the same constructs as the 10,000,000: the
items of ranges, the inputs of `for`, `some`, `every`, `!` and the
higher-order functions, and calls of inline functions. Node tests, comparisons
and ordinary function calls are not counted. The keys of a document share one
allowance of the same size. Node counts exclude namespace nodes. The bound grows
with the document, so a large document can still take a long time under a costly
schema; it is not a time limit. Calling `xpath::evaluate` directly applies only
the per-expression limits.

**Namespace nodes** are built for every element, one for each binding in scope,
`xml` included. Streaming does not know the document's length: it holds at most
1,000,000 at once, counting the document element and the current record.

Each returns an error when exceeded — never a panic and never a crash. Six
`cargo-fuzz` targets exist to keep that true; see [testing/](../testing/index.md).

## Security posture

- **No external entity resolution, ever.** The parser does not process DTD
  entity declarations at all, so XXE is structurally impossible rather than
  merely disabled. A reference to a DTD-declared entity is an error, not a
  silent empty expansion.
- **No implicit network access.** The default resolver reads local files and
  refuses `http:` and `https:` URIs with a message saying so. An application
  that wants network fetches supplies its own `Resolver` and owns that choice.
- **No unsafe code.** The crate is `#![forbid(unsafe_code)]`.

## Measured against the reference implementation

The ISO Schematron reference implementation compiles a schema into a
validator. The [differential suite](../testing/index.md) compares ordered
findings, diagnostics, flags, roles, rule firings and locations.

On the Ubuntu CI runner, **24 of 31 corpus cases agree**. The seven
differences are listed in `tests/differential.rs` and explained here or in
[Known divergences](#known-divergences). On macOS with libxslt 1.1.35,
22 agree and two fail to run because of variable redeclarations
(`let-shadowing` and `let-phase-scope`).

### Rules on text, comments and processing instructions

The reference generates a template for a `context="text()"` rule and then
never visits a text node: its traversal recurses with `select="@*|*"`, so it
walks elements and attributes only. A rule written against `text()`,
`comment()` or `processing-instruction()` therefore cannot fire, silently.

This crate visits all seven node kinds, so such a rule works. See
[validation/](../validation/index.md), which documents the visiting order.

### A `let` that shadows another

The reference can generate two global XSLT variables with the same name.
Some libxslt releases reject the redeclaration. Where it runs, the
differential test checks the resulting value. This crate implements four
nested scopes, with an inner binding shadowing an outer one.
See [validation/](../validation/index.md).

### Comparing locations

The differential test resolves each pair of locations against the input.
It checks that each selects one node and that their union selects one node.
It skips the comparison when a reference path selects no unique node or
uses the reference's unreliable namespace positions. For example, the
reference can emit `/@x` for a nested attribute. This crate emits
`/root[1]/c[1]/@x`. The corpus independently checks that every location
from this crate selects exactly one node.

### XPath 2.0 and 3.0

The [Saxon comparison](../testing/index.md#xpath-20-and-30) checks selected
expression results. It does not measure agreement over entire schemas.

## Known defects

Found by the 2026-12-22 audit and not yet fixed. These are defects, not
decisions: each entry goes when its fix lands. The
[task list](../../../tasks.md#audit-2026-12-22) has the acceptance checks.

| ID | Until it is fixed |
|---|---|
| E01 | Under XPath 2.0 and 3.0, `@a = true()` asks whether `@a` exists and ignores its value. Write `xs:boolean(@a)`, or compare with a string. |
| E02, E03 | A schema with very deeply nested closures or chained includes can abort the process instead of returning an error. Compile untrusted schemas in a separate process. |
| E04 | Attributes with no whitespace between them are accepted. |
| E05 | `xs:byte`, `xs:short` and the other types derived from `xs:integer` are accepted, but their ranges are not checked. |
| E06–E08 | Under XPath 2.0 and 3.0, `data(@a) = 1` compares as strings, and some conversions, empty operands and aggregates give `NaN`. |
| E09 | `\w` matches `_`, and some regular expression syntax outside XML Schema is accepted. |
| E10–E12 | The cap on expanded rule items applies to each rule, not the schema. Many `pattern/@documents` targets, or deep namespace redeclaration, take quadratic time. |
| E13 | `extends rule` finds an abstract rule only in the same pattern. |
| E14 | `<p>` inside `<rule>`, and rich text inside `<active>`, are refused. |
| E15 | A schema whose patterns are all abstract passes every document. |

## Known divergences

1. **Rule context patterns** are matched by the rooted `//` reduction
   described in [validation/](../validation/index.md), not by a dedicated XSLT
   pattern matcher. For the pattern subset Schematron schemas use, the results
   agree. A context pattern with a leading reverse axis is rejected rather
   than guessed at.
2. **`value-of` on a node-set** uses the first node in document order, matching
   XSLT 1.0's `xsl:value-of`. Some XSLT 2.0-based Schematron implementations
   concatenate all nodes instead. If you depend on that, select explicitly.
3. **Report order** is pattern order, then document order of matched nodes,
   then assertion order within a rule. The standard does not mandate an order;
   this one is deterministic and matches the reference implementation.
4. **The `following` axis taken from an attribute node** includes the
   attribute's own element's children. XPath 1.0 orders an element's
   attributes after the element and before its children, and defines
   `following` as everything after the context node in document order barring
   the *context node's* descendants — and an attribute has none. So for
   `<e x="1"><a/><a/></e><a/>`, `@x/following::a` selects three nodes here.

   The ISO reference implementation selects one: libxml2 answers as though
   the attribute stood where its element stands. This crate is not guessing —
   Java's XPath engine, an independent implementation, gives three as well,
   which puts the reference in the minority rather than in the right. Pinned
   by `tests/corpus/following-axis-from-attribute/` and listed in the
   differential test's `KNOWN_DIVERGENCES`, so if libxml2 changes, the test
   says so.

   `preceding` from an attribute agrees everywhere, because an attribute's
   element is its ancestor and ancestors are excluded from `preceding` by
   every reading.
5. **A rule context of `@x` does not claim `@p:x`.** An unprefixed name test
   names the no-namespace name, for attributes exactly as for elements.

   The reference disagrees, and here it contradicts itself: the ISO
   stylesheets compile the context to `match="@x"`, and libxslt's template
   matcher then matches namespaced attributes of the same local name — while
   libxml2's XPath, the same library, counts `//@x` correctly as excluding
   them. Java's XPath agrees with libxml2. So a schema with rules on both
   `@x` and `@p:x` gets the first rule claiming everything under the
   reference, and correct behaviour here.

   Elements are unaffected in both, and `@p:x` correctly matches only itself.
   Pinned by `tests/corpus/namespaced-attribute-context/`.
6. **`@flag` and `@role` are inherited from the rule** by an assertion that
   sets neither. The reference emits neither on such a finding.

   The standard does not state inheritance either way, so this is a reading
   rather than a defect on either side — but it is not an arbitrary one. The
   ISO grammar permits `rule/@flag`, and under the reference that attribute
   has no observable effect whatsoever: it reaches neither the finding nor the
   `fired-rule` event. A permitted attribute that does nothing is the weaker
   reading. Flags exist to classify findings for filtering — `--flag error` is
   the point of them — and a rule saying "everything I match is a warning" is
   the natural way to write that.

   An assertion's own `@flag` or `@role` always wins over the rule's, in both
   implementations. Pinned by `tests/corpus/rich-metadata/`.
7. **`@subject` moves the reported location** to the node the assertion is
   about, rather than the rule's context node. The reference reports the
   context node.

   Its own source settles this one. The skeleton's `linkableParms` template
   says:

   > ISO SVRL does not have a subject attribute to match the Schematron
   > subject attribute. Instead, the Schematron subject attribute is folded
   > into the location attribute

   and then makes no use of the `$subject` parameter it has just declared. The
   reference states this crate's behaviour as the intended one and does not
   carry it out. Pinned by `tests/corpus/subject/`.
8. **A location counts position within its own namespace.** The reference
   counts among siblings sharing the *local name* alone, while emitting a
   predicate that filters on namespace too — so the number and the node set
   it indexes disagree.

   For `<root><a/><p:a/><a/><p:a/></root>` the reference reports the first
   `p:a` as `…[2]`, which resolves to the *second* one, and the second as
   `…[4]`, which resolves to nothing. Checked by resolving its own output with
   libxml2. This crate reports `[1]` and `[2]`.

   Pinned by `tests/corpus/namespaced-sibling-position/`. Because of this the
   differential test does not compare locations naming a namespaced element;
   it still requires this crate's own location to resolve to exactly one node
   in every case.
9. **Whitespace between two inline elements in a message is preserved.** A
   message is mixed content, and the text between `<name/>` and `<emph>` is
   character data like any other.

   The reference loses it, and structurally cannot do otherwise: the validator
   it generates is itself an XSLT stylesheet, and XSLT 1.0 strips
   whitespace-only text nodes from a stylesheet. So `<name/> <emph>e</emph>`
   reports `ae` there and `a e` here. Text with any non-whitespace content —
   `<name/> and <emph>e</emph>` — is preserved by both, which is why this
   almost never shows up in a real schema.

   Pinned by `tests/corpus/message-inline-whitespace/`.
