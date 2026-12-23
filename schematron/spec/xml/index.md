# XML data model and parser

Schematron is defined over the XPath data model, so matching a rule context
or evaluating a test always needs a real XPath tree — never a bare stream of
events with no tree behind it. `schematron::xml` provides that tree.

That tree need not span the whole document at once, though: streaming
validation ([streaming/](../streaming/index.md)) builds the same tree one
record at a time, in bounded memory, for schemas whose rules are local to a
record's own subtree. Everything below describes the tree itself; how
streaming reuses one arena slot across records rather than growing it
without bound is `spec/streaming/`'s own story, not repeated here.

## Tree representation

An arena. `Document` owns `Vec<NodeData>`; a `NodeId` is an index. This gives
cheap copyable node handles, O(1) parent and child access, and no reference
cycles for the borrow checker to fight over.

```rust
pub struct Document { /* nodes, root, base_uri */ }
pub struct NodeId(usize);

pub enum NodeKind {
    Root, Element, Attribute, Namespace, Text, Comment, ProcessingInstruction,
}

pub struct QName { pub prefix: Option<String>, pub local: String, pub uri: Option<String> }
```

Each node carries: kind, parent, children, attributes, namespace nodes, an
expanded name, a value, and a document-order index.

## The seven node kinds

XPath 1.0 requires all seven. Attribute and namespace nodes are real nodes
with the element as parent, but they are *not* children of it: they are
reached only through the `attribute` and `namespace` axes. The crate models
this by storing them in separate `attributes` and `namespaces` vectors, so
`child::node()` never returns them.

## Document order

Assigned once, during construction, as a monotonically increasing counter in
this visit order:

1. root
2. element start
3. the element's namespace nodes
4. the element's attribute nodes
5. the element's children, recursively

Node-set comparison, `position()`, `<<`-style ordering, and the "first node in
document order" rule of `value-of` all reduce to comparing this index.

## String values

Per XPath 1.0:

| Kind | String value |
|---|---|
| Root, Element | Concatenation of all descendant text nodes, in document order |
| Attribute | The normalised attribute value |
| Namespace | The namespace URI |
| Text | The character data |
| Comment | The comment content, without `<!--` and `-->` |
| ProcessingInstruction | The content after the target and its whitespace |

## Parsing

Byte input → tree, using `quick-xml` as the low-level tokenizer (pure Rust)
with the crate supplying namespace resolution, entity expansion, and tree
construction.

Handled:

- Names, literal characters and the XML declaration are checked against the
  XML 1.0 fifth edition productions in both readers: element, attribute and
  prefix names are NCNames, a processing-instruction target is a Name, every
  literal character is a `Char`, and a declaration states a version, then
  optionally an encoding and `standalone`, in that order.
- XML declaration; UTF-8 and UTF-16 input, transcoded to UTF-8 internally. Any
  `encoding` declaration must name `UTF-8` or `UTF-16` (`UTF-16LE` / `UTF-16BE`)
  and match the decoded byte order; unsupported encodings such as `ISO-8859-1`
  and mismatches between byte encoding and declaration are rejected. A byte
  stream may start with only one byte-order mark, in UTF-8 or UTF-16. A second
  mark would hide the declaration from the encoding check.
- Element depth is capped at `xml::MAX_DEPTH` (`1024`), and namespace nodes are
  capped at `xml::MAX_NAMESPACE_NODES` (`1,000,000`, plus one per byte in
  whole-document mode).
- A document has exactly one document element. The parser accepts comments,
  processing instructions and XML whitespace around it. A second element,
  a CDATA section or other character data there is a parse error. The
  streaming reader uses the same checks. [XML 1.0 §§2.1 and 2.8](https://www.w3.org/TR/2008/REC-xml-20081126/#sec-well-formed)
- Namespace declarations, including default namespaces and undeclaration
  (`xmlns=""`), with correct scoping. Namespaces in XML 1.0 §§2–3 constraints
  are enforced: prefixes and local names must be non-empty NCNames, prefix
  unbinding (`xmlns:p=""`) is rejected, the `xml` prefix may only bind to
  `http://www.w3.org/XML/1998/namespace` (and no other prefix may bind to it),
  and neither the `xmlns` prefix nor `http://www.w3.org/2000/xmlns/` may be
  declared.
- The five predefined entities and legal XML 1.0 numeric character references
  (`&#...;` and lowercase `&#x...;`, restricted to XML 1.0 §2.2 `Char`).
- CDATA sections, merged into adjacent text.
- Comments and processing instructions, preserved as nodes. A comment
  containing `--`, or ending `--->`, is **rejected**: XML 1.0 section 2.5
  forbids it, and the underlying tokeniser does not check unless asked. A
  document only this parser would accept is worse than one it refuses, since
  the whole point of the answer is that other tools would agree with it.
- `xml:` prefix bound implicitly to `http://www.w3.org/XML/1998/namespace`.
- **Attributes must be separated by white space.** `<a b='1'c='2'/>` is a parse
  error, which the underlying tokeniser does not report.
  [XML 1.0 productions 40 and 44](https://www.w3.org/TR/2008/REC-xml-20081126/#NT-STag)
- **Duplicate attributes are rejected.** A tag in which an attribute name,
  namespace declarations included, appears twice is a parse error. So is a
  tag in which two attributes share a namespace URI and local name under
  different prefixes. [XML 1.0 WFC: Unique Att Spec](https://www.w3.org/TR/2008/REC-xml-20081126/#uniqattspec);
  [Namespaces in XML 1.0 §6.3](https://www.w3.org/TR/xml-names/#uniqAttrs)
- **End-of-line handling.** Before anything else reads them, a literal
  CR LF pair and a lone CR become LF in text, CDATA, comments, processing
  instructions and attribute values. The reference `&#13;` still yields a
  carriage return. [XML 1.0 §2.11](https://www.w3.org/TR/2008/REC-xml-20081126/#sec-line-ends)
- **Attribute-value normalization** for CDATA-typed attributes (all of
  them, since no DTD is read). Each literal tab and line end in an attribute
  value becomes a space. A character reference such as `&#9;` keeps the
  character it names. [XML 1.0 §3.3.3](https://www.w3.org/TR/2008/REC-xml-20081126/#AVNormalize)

An error carries a line and a column from 1, in characters. An illegal
character, `]]>` and text outside the document element are located exactly, as
is input that is not UTF-8 or UTF-16. An attribute's error is at its name, and
any other error at the start of its construct. Streaming gives the same numbers.

Deliberately not handled, and reported as errors rather than guessed at:

- DTD internal subsets defining entities. A `<!DOCTYPE>` is skipped, but a
  reference to an entity it defines is an error.
- External entity resolution. This is a security boundary: the parser never
  fetches an external entity, so XXE is structurally impossible.

## Text node handling

Adjacent character data, CDATA, and entity references coalesce into one text
node. Whitespace is preserved exactly; the crate never strips whitespace-only
text nodes, because Schematron rules legitimately match `text()`.

## Subtree ranges

Alongside its document-order index, each node stores the highest order value
in its own subtree, and its one-based position among siblings sharing its kind
and expanded name. Both are computed by one pass over a subtree,
`Document::finalize_subtree` — normally run once, over the whole tree, when
it is built; streaming validation instead runs it once per record, over
just that record's own subtree, and corrects the record's own sibling
position separately, since a reused arena slot's parent only ever has one
child attached when that pass runs. See [streaming/](../streaming/index.md).

They exist because the obvious implementations are quadratic, and this crate's
whole job is to visit every node of a document:

- "is `x` a descendant of `y`" becomes an integer range check rather than a
  membership test against a collected set.
- Generating an SVRL `@location` becomes O(depth) rather than O(siblings),
  which matters because a location is generated for every finding, and a
  document with ten thousand siblings is exactly the shape Schematron gets
  pointed at.

The benchmark that caught the second one is `bench_validate`; fixing it made
validating a 10 000-element document fourteen times faster.

Three more costs are kept linear, for a rule that runs on every one of many
nodes. `bench_xpath` measures each under `xpath_scaling`:

- A step whose first predicate is a number, such as `following-sibling::*[1]` or
  `preceding::x[1]`, walks its axis only as far as the node it selects. A
  node's place among its siblings is found by binary search.
- `id()` looks values up in an index of the document, built on the first call.
  Each document that `document()` or `pattern/@documents` loads has its own.
- Comparing two node-sets does not try every pair. `=` and `!=` hash one side,
  and `<`, `<=`, `>` and `>=` compare only the least and greatest numbers.

A step that must read its whole axis, such as `count(preceding-sibling::*)`, still
costs the length of that axis for each node.

## Escaping

`schematron::xml::escape_text` and `escape_attribute` render text back out for
SVRL, escaping `<`, `>`, and `&` in content, and additionally `"` and the
whitespace characters that attribute-value normalisation would otherwise
collapse.
