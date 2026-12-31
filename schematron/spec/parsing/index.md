# Schema parsing and compilation

Turning a `.sch` file into something runnable happens in five passes. Each
pass is a separate function so that each can be tested and each can report
errors that name a source location.

```
bytes ──1── XML tree ──2── includes resolved ──3── model ──4── abstracts
      expanded ──5── compiled Schema (XPath pre-parsed)
```

## Pass 1 — parse as XML

The schema is an XML document. It is parsed with the crate's own parser
([xml/](../xml/index.md)). A schema that is not well-formed XML fails here.

## Pass 2 — resolve `include` and `extends href`

`<sch:include href="U"/>` is replaced, in place, by the *document element* of
the document at `U`. `U` is resolved against the base URI of the including
document, so relative includes nest correctly.

Rules:

- Includes are resolved depth first, before the model is built, so an included
  fragment may itself contain includes.
- A cycle is an error naming the full chain, not a stack overflow.
- Inclusion depth is capped (default 64) as a denial-of-service guard.
- `href` is resolved by the crate's `Resolver`, which by default reads the
  local filesystem relative to the schema and refuses absolute `http(s)` URIs.
  Network access is opt-in, never implicit.
- `href` is a URI reference: `FileResolver` and `DirectoryResolver` decode
  `%XX`, so `my%20rules.sch` is the file `my rules.sch`, and a percent sign in a
  file name is written `%25`. Text that is not such an escape stays as written.
  The base URI is a plain path, decoded only if it starts with `file://`.
- Each document is read and parsed once, however many of its fragments are
  included from one place.

### What each one splices

`<sch:extends href="U"/>` resolves in this same pass, and differs from
`include` in exactly one way: it is replaced by the **children** of the
element `U` names, not by the element itself. That is what makes it useful
inside a `rule` — the rule already exists, and what it wants is the
assertions, not another `rule` wrapped around them.

| Directive | Replaced by |
|---|---|
| `<include href="lib.sch#dated"/>` | the `rule` element `dated` |
| `<extends href="lib.sch#dated"/>` | the assertions inside `dated` |

The children-splicing semantics come from the reference implementation, which
marks them experimental; the `@href` attribute itself is in the ISO grammar,
which lets `extends` carry either `@rule` or `@href`.

`<sch:extends rule="ID"/>` names an abstract rule in this same schema rather
than a document, so it is left alone here and resolved in pass 4.

### Fragment identifiers

An `href` may end in `#id`, which selects one element instead of the document
element. With no DTD there is no attribute typed `ID`, so an element is
addressed by `@id` or `@xml:id` — the same convention the XPath `id()`
function uses here.

- `lib.sch#dated` — the element `dated` in `lib.sch`.
- `#dated` — the element `dated` in the document already being read.
- `lib.sch#` — a trailing `#` is no fragment; the document element.

Only elements in the Schematron namespace are addressable, which is what lets
a fragment reach a schema embedded in a larger host document.

The fragment is part of a target's identity for cycle detection: two
fragments of one document are two targets, and only re-entering the *same*
one is a cycle.

## Pass 3 — build the model

The tree is walked and mapped onto the types in [data-model/](../data-model/index.md).
This pass validates the schema against Schematron's own content model:

- Unknown elements in the Schematron namespace are errors, inside messages too.
  A known element that is merely out of place inside a message keeps its text
  and loses its markup.
- Elements from foreign namespaces are ignored, per the standard, which allows
  schemas to carry annotations from other vocabularies.
- Required attributes are checked here: `ns/@prefix`, `ns/@uri`,
  `assert/@test`, `report/@test`, `let/@name`, `param/@name`, `param/@value`,
  `active/@pattern`, `phase/@id`, `diagnostic/@id`.
- Two `param` elements with one `@name` in a pattern are an error.
- Mutually exclusive attributes are checked here: a rule may not be both
  abstract and have a context; a pattern may not be both abstract and `is-a`.

## Pass 4 — expand abstractions

Two independent expansions, in this order. First, two abstract patterns with
one `@id`, or two abstract rules with one `@id` in a pattern, are an error: a
reference could not tell them apart. A schema whose patterns are all abstract is
an error too, as one with no pattern is: it would check nothing, and pass every
document.

### Abstract rules

For each `<extends rule="R"/>` in a concrete rule, the assertions and `let`
bindings of abstract rule `R` are spliced into the extending rule **at the
position of the `extends` element**, so ordering — which determines report
order — is preserved. Extension is transitive; a cycle is an error.

The position counts for variables too. Every `let` of an expanded rule is bound
before its first assertion, in body order: a variable of `R` may use one that
the extending rule binds before the `extends`, and the extending rule may use
`R`'s after it.

**One expanded rule binds each variable name once.** Counting its own `let`s and
all those spliced in, transitively, a second binding of a name is a schema
error that names the variable and the rule. With two bindings, the later would
replace the earlier under the assertions written against it: extending two rules
that each call their variable `v` would check the wrong value and could report
a broken document as valid. The reference implementation refuses the
redefinition too. The same name in different scopes (schema, phase, pattern and
rule) remains legal; see [validation/](../validation/index.md#variable-scoping).

`R` is an abstract rule of the pattern in which the `extends` is written. If that
pattern has none with that `@id`, it is the one in any other pattern of the
schema, before or after. If several other patterns have one, the reference is an
error. The abstract rule's expressions see the variables of the rule and pattern
that extend it, not those of the pattern it is written in.

An abstract rule that nothing extends must still parse: a syntax error in one of
its expressions is an error. Its functions, prefixes and variables are not
checked, because they may belong to another schema that shares the rule. Rules in
an abstract pattern are not checked at all, nor, in a schema that has one, are
expressions with a `$`: a parameter may stand for any text.

### Abstract patterns

For each pattern with `is-a="P"`:

1. Look up abstract pattern `P`. A missing target is an error.
2. Collect the instance's `param` children into a name→value map.
3. Deep-copy `P`'s rules into the instance.
4. In every `@context`, `@test`, `@select`, `@value`, `@subject`, and in the
   `select` of every `value-of`, textually replace each `$name` with the
   corresponding value.

The substitution rule is deliberately narrow, matching the reference
implementation: a `$` followed by a valid XPath QName, where that QName is a
declared parameter. `$name` inside a string literal is still substituted —
this is textual substitution, as the standard defines it. A `$` followed by
an undeclared name is left alone, so it can still resolve as a `let` variable.
Substitution is single-pass: a value containing `$x` does not re-expand.

After this pass, no abstract pattern and no abstract rule remains in the
runnable set.

## Pass 5 — compile expressions

Every XPath expression in the schema is lexed and parsed **once**, at compile
time, and cached on the schema, keyed by its source text — so two rules
sharing a test share one compiled expression. The expressions compiled are:

- `rule/@context` and `key/@match`, additionally checked for being a legal
  match pattern, which may not use `current()` (see
  [validation/](../validation/index.md#context-matching))
- `assert/@test`, `report/@test`
- `let/@value`
- `value-of/@select`, `name/@path`, including mixed titles and paragraphs at every scope
- `pattern/@documents`, `rule/@subject`, `assert/@subject`

This pass also checks everything that can be checked without a document:

- Function names and arities, including naming XPath 2.0 functions as such.
- Namespace prefixes, against the schema's `ns` declarations. The error lists
  the prefixes the schema *does* declare.
- `assert/@diagnostics` and `assert/@properties` references.
- `active/@pattern` and `schema/@defaultPhase` references.
- That each `rule/@context` is a legal XSLT match pattern.

- That every `$name` could be bound by something.

### Variable checking is conservative

A variable can be bound at four schema scopes — schema, phase, pattern, rule —
and, under XPath 2.0, by a `for`, `some` or `every` expression that encloses
the reference. Most of that is known statically. One part is not: whether a
phase-level `let` applies depends on which phase runs, and under `#ALL` no
phase-level `let` applies at all.

So the check is deliberately **conservative**. A reference is an error only
when the name is bound by *nothing anywhere* — no schema, phase, pattern or
rule `let`, and no enclosing expression binding. That catches every typo with
**no false positives**, which is the only kind of check worth having in a
compiler: one that cried wolf would be turned off.

What it does not catch is a variable that exists but is out of reach — bound
by phase `strict` while the run is phase `quick`. That remains a validation
error, reported with the list of names actually in scope at the point of
failure. The two checks are complements: the compile-time one catches
misspelling, the runtime one catches misplacement.

Consequences: a syntax error, an unknown function, or a prefix with no `ns`
declaration is reported when the schema is loaded, naming the element and the
expression — not silently at validation time. And validating N documents with
one schema parses each expression once, not N times. The
`compile_once_validate_many` benchmark exists to keep that honest.

The result is a `Schema`, which is `Send + Sync` and immutable, so one
compiled schema can validate documents on many threads concurrently.
