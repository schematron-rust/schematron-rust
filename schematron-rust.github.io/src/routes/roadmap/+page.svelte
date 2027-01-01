<script lang="ts">
  import { Card, Details, InsetText, InformationCallout, WarningCallout, Separator, CallToAction, SectionHeading } from '@lilydesignsystem/svelte-headless';
  import { REPO, VERSION, specUrl } from '#lib/site.js';
  import type { PageData } from './$types';

  let { data }: { data: PageData } = $props();

  const SHIPPED: string[] = [
    'Pure Rust XML parser and XPath data model, with no external entity resolution and therefore no XXE',
    'Complete XPath 1.0 engine: all axes, all 27 core functions, XPath 1.0 comparison and conversion semantics',
    'Schematron model, parser, include resolution, abstract pattern and abstract rule expansion',
    'Validation with first-matching-rule-wins, phases, four let scopes, diagnostics, properties, subjects, flags, roles',
    'SVRL, JSON, and human-readable text reports — and SVRL reading, making the format bidirectional',
    'CLI with phase selection, output formats, flag filtering, and exit codes',
    'Cross-document node-sets and XPath document(), costing nothing for schemas that do not use it',
    'document(uri, base), closing the last ISO gap under the XPath 1.0 binding',
    'Schema linting: the mistakes the model makes easy, caught without a document',
    '--portability: constructs that behave differently under other processors, each backed by a measured divergence',
    'Keys: <sch:key> and key(), turning a quadratic cross-reference check into a linear one',
    'Static variable checking: a misspelled $name fails when the schema loads',
    'Opt-in parallel pattern evaluation, with a report identical to the sequential one',
    'XPath 2.0 phases 1 through 3: bindings, regular expressions, sequences, dates, durations, comparisons, and the type operators',
    'XPath 2.0 kind tests as path node tests — element(), attribute(id), document-node()',
    'XPath 2.0 phase 4: the numeric type hierarchy — instance of recognizes xs:integer, xs:decimal and xs:float as well as xs:double, tracked for literals and explicit casts',
    'Differential and generated testing against the ISO reference implementation',
    'Fuzz targets, criterion benchmarks, clippy pedantic, corpus test suite, runnable examples, and the specification',
    'A full audit in 0.19.0: bounded evaluation and schema expansion, stricter XML and Namespaces conformance, and a DirectoryResolver for untrusted input',
    'Limits in 0.20.0 on namespace nodes, collected strings and XPath work per pattern, with further XML and XPath conformance fixes',
    'Checked XML encoding declarations, XML Schema regular expression classes, and further XPath 2.0 and 3.0 conformance fixes in 0.21.0',
    'Document identity fixes, rejection of duplicate UTF-16 byte-order marks, incremental sequence limits across tokenize(), data() and distinct-values(), and checks against Saxon-HE for selected XPath expressions in 0.21.2–0.21.3',
    'Validation, resource limit and ISO conformance fixes in 0.23.0–0.24.0, with Saxon-HE comparisons for untyped values, empty operands and aggregates',
    'Text comparison by code point, expressions as path steps, comments, and more of the XPath 2.0 and 3.0 function library, checked against Saxon-HE with generated expressions, in 0.25.0',
    'Path steps that preserve repeated inputs, decimal duration arithmetic, linear string sequence comparisons and destination-aware validation of generated files in 0.26.0',
    'Rootless Podman FROM scratch static musl container image with reproducible online and offline builds, Trivy Cargo.lock scanning, CycloneDX SBOM, SLSA provenance, OpenSSH Ed25519 bundle signing, and loopback zot registry verification in 0.26.1',
    'Exact decimal seconds near midnight, mixed-content titles, annotation XPath checks and corrected external rule coverage in 0.27.0',
    'Lean default schematron wrapper (no default features, new full feature), #[non_exhaustive] report options, richer schematron fake mixed-content/regex/reference synthesis, expanded --portability checks and MSRV 1.99 in 0.28.0',
    'Fixes for clean results on invalid documents, crashes and resource limits, and a default limit on report size, in 0.29.0',
    'Five more lints — unused variables, empty rules, empty patterns, duplicate assertion tests, phases that activate nothing — and rule shadowing generalised from three special cases to pairwise subsumption',
    'extends href, with fragment identifiers on both it and include',
    'A denial of service in nested ranges and for loops, found by fuzzing, closed with a budget shared across every nested construct in one expression',
    'Three optimisations found by profiling: linear location building, rule claims in a vector rather than a hash map, and a fused walk for the common rule context',
    'XPath 2.0 phases 5 through 9: the remaining sequence functions, cardinality assertions and atomization, deep-equal(), resolve-uri(), and the adjust-*-to-timezone() family',
    'XPath 3.0 phase 1: function items — inline function expressions, named function references, dynamic calls — and a real for-each(), the one function they exist for',
    'XPath 3.0 phase 2: the arrow operator => and string concatenation ||',
    'A stack overflow in eight repeating binary operators, found by fuzzing, closed with a shared parse_binary_chain helper',
    'XPath 3.0 phase 3: the rest of the higher-order sequence functions — filter, fold-left, fold-right, for-each-pair — and function-item introspection',
    'XPath 3.0 phase 4: the simple map operator !, plus the let expression found while documenting it',
    'EQNames, Q{uri}local, for node name tests — the other gap phase 4 found, plus a stack-overflow regression in the recursion-depth margin, caught by fuzzing and closed the same day',
    'Union types retracted as a gap, not implemented as one — neither the XPath 3.0 nor 3.1 grammar has a (T | T) union-type literal at all, so the syntax this roadmap once cited was never real XPath to begin with',
    'Streaming validation, requested by the maintainer, overriding an earlier deferral here — one repeating record parsed, matched, fired, and discarded at a time, for schemas provably local to it, with no rework of the arena or NodeId model after all: verified with a counting allocator that live bytes stay identical at 10,000, 100,000, and 1,000,000 records'
  ];
</script>

<svelte:head>
  <title>{data.title}</title>
</svelte:head>

<div class="page-header">
  <h1>Roadmap</h1>
  <p>
    What is shipped, what is next, and — just as usefully — what was considered
    and rejected. <a href={specUrl('roadmap/index.md')}>spec/roadmap/</a> is the
    source.
  </p>
</div>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow={'Shipped through ' + VERSION} heading="Done" level={2} />

  <InformationCallout label="The headline">
    <p>
      With <code>document(uri, base)</code> in 0.5.0, <strong>every element of
      ISO/IEC 19757-3 is implemented</strong> under the XPath 1.0 binding.
    </p>
  </InformationCallout>

  <ul>
    {#each SHIPPED as item}
      <li>{item}</li>
    {/each}
  </ul>

  <p>
    The <a href={REPO + '/blob/main/schematron/CHANGELOG.md'}>changelog</a> has the
    release-by-release detail.
  </p>
</section>

<Separator label="Section break" />

<section class="section prose">
  <SectionHeading
    class="section-heading-start"
    eyebrow="Next"
    heading="Release and distribution"
    level={2}
  />

  <p>
    The <a href={REPO + '/blob/main/tasks.md'}>release checklist</a> tracks
    the next release, package repositories and container distribution.
  </p>

  <p>
    To help extend <a href={specUrl('streaming/index.md')}>streaming validation</a>,
    share a schema and document where each record can be checked independently
    but <code>--stream</code> refuses the schema. We can then compare the
    findings, order and locations with whole-document validation.
  </p>

  <Details summary="Blocked — no_std core">
    <p>
      The claim was that only I/O and the resolver need <code>std</code>. They
      are not the obstacle: <code>quick-xml</code>, which this crate's XML
      parser is built on, declares no <code>no_std</code> support and reaches
      for <code>std::io</code> and <code>std::error</code> throughout. Nothing
      in the tree can be parsed without it, so a <code>no_std</code> build would
      validate nothing.
    </p>
    <p>
      <code>regex</code>, the dependency that looked likelier to block it, turns
      out to be <code>#![no_std]</code> already and would only need its
      <code>std</code> feature dropped.
    </p>
    <p>
      So the real price is a hand-written XML tokenizer replacing a
      heavily-fuzzed one — a correctness risk taken <em>in a validator</em>,
      whose whole value is being right — bought for a target that WebAssembly,
      the plausible use case, already reaches with <code>std</code>. Not worth
      it on today's evidence.
    </p>
  </Details>
</section>

<Separator label="Section break" />

<section class="section prose">
  <SectionHeading
    class="section-heading-start"
    eyebrow="Examined and abandoned"
    heading="Recorded so they are not proposed again"
    level={2}
  />

  <div class="card-grid">
    <Card heading="A lint for a context that can never match" headingLevel={3}>
      <p>
        There is no vocabulary to check against. Schematron declares no element
        names of its own; it is layered on a grammar — a DTD, XML Schema, RELAX
        NG — that it cannot see. Inferring one from the names the schema happens
        to mention is circular: a context naming an element no test mentions is
        entirely normal. This would need the grammar as a second input, which is
        a different feature.
      </p>
    </Card>
    <Card heading="A lint for a report that reads like a requirement" headingLevel={3}>
      <p>
        Confusing <code>assert</code> with <code>report</code> is the classic
        Schematron mistake, and catching it would be valuable. But the only
        available signal is the wording of English prose, and a lint that
        misfires on "this invoice must be reviewed manually" teaches its reader
        to ignore the linter — the one outcome worth avoiding above all.
      </p>
    </Card>
  </div>
</section>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Not planned" heading="Out of scope, on purpose" level={2} />

  <WarningCallout role="note" label="Not planned">
    <ul style="margin: 0;">
      <li>
        <strong>Compiling to XSLT.</strong> That is the reference
        implementation's approach, and the thing this crate exists to avoid.
      </li>
      <li><strong>FFI bindings to <code>libxml2</code>.</strong> Same reason.</li>
      <li>
        <strong>A general-purpose XSLT processor.</strong> Out of scope; use the
        XPath engine.
      </li>
    </ul>
  </WarningCallout>

  <InsetText>
    <p>
      A roadmap item here is not a refusal to discuss it — it is a record of the
      reasoning, so a new argument can be weighed against the old one instead of
      restarting it.
    </p>
  </InsetText>

  <p style="margin-top: 2rem;">
    <CallToAction class="button button-primary" href={REPO + '/issues'}>Make the case for something</CallToAction>
    <CallToAction class="button button-secondary" href={specUrl('roadmap/index.md')}>spec/roadmap/</CallToAction>
  </p>
</section>
