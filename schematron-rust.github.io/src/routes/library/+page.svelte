<script lang="ts">
  import { InsetText, Separator, SummaryList, SummaryListItem, CallToAction, SectionHeading } from '@lilydesignsystem/svelte-headless';
  import CodeBlock from '#lib/CodeBlock.svelte';
  import { VERSION, MSRV, DOCS_RS, specUrl } from '#lib/site.js';
  import type { PageData } from './$types';

  let { data }: { data: PageData } = $props();
</script>

<svelte:head>
  <title>{data.title}</title>
</svelte:head>

<div class="page-header">
  <h1>Library</h1>
  <p>
    Compile a schema once; validate many documents. The full API surface is
    <a href={specUrl('api/index.md')}>spec/api/</a> and
    <a href={DOCS_RS}>docs.rs</a>.
  </p>
</div>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Install" heading="Add the crate" level={2} />

  <CodeBlock label="Add the dependency"><code>{`cargo add schematron`}</code></CodeBlock>

  <SummaryList label="Crate facts">
    <SummaryListItem term="Version">{VERSION}</SummaryListItem>
    <SummaryListItem term="MSRV">{MSRV} — policy: current stable minus two</SummaryListItem>
    <SummaryListItem term="Features"><code>serde</code>, <code>cli</code>, <code>fake</code></SummaryListItem>
    <SummaryListItem term="Unsafe code">None</SummaryListItem>
    <SummaryListItem term="Licence">MIT, Apache-2.0, BSD-3-Clause, GPL-2.0-only, GPL-3.0-only, OGL-UK-3.0, or CC-BY-SA-4.0, at your option</SummaryListItem>
  </SummaryList>

  <InsetText>
    <p>
      Version 0.27.0 enables <code>serde</code> and <code>cli</code> by default.
      The source checkout starts with no features and adds <code>full</code>
      for all three. To use JSON reports with either version, run
      <code>cargo add schematron --features serde</code>.
    </p>
    <p>
      The <code>serde</code> feature adds <code>serde</code>,
      <code>serde_json</code>, and <code>Report::to_json</code>; the
      <code>cli</code> feature adds <code>schematron::cli</code> and
      <code>clap</code>. SVRL and text output are always available. The
      <code>fake</code> feature adds
      <code>schematron::fake</code>, which writes documents that satisfy a schema.
    </p>
    <p>
      The crate is a thin wrapper: the implementation is in
      <code>schematron-core</code>, and everything is re-exported under
      <code>schematron::</code>.
    </p>
  </InsetText>
</section>

<Separator label="Section break" />

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="The shortest useful program" heading="Validate a document" level={2} />

  <CodeBlock label="Validate a document"><code>{`use schematron::{Document, Schema};

fn main() -> schematron::Result<()> {
    // Compiling is the expensive step: it resolves includes, expands
    // abstractions, and parses every XPath expression in the schema.
    let schema = Schema::from_path("rules.sch")?;
    let document = Document::from_path("data.xml")?;
    let report = schema.validate(&document)?;

    if report.is_valid() {
        println!("valid");
    } else {
        for failure in report.failures() {
            println!("{}: {}", failure.location, failure.text);
        }
    }
    Ok(())
}`}</code></CodeBlock>
</section>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Reports" heading="A report is data, not text" level={2} />

  <p>One run renders three ways:</p>

  <CodeBlock label="Three renderings of one report"><code>{`let svrl = report.to_svrl();   // SVRL, for other Schematron tooling
let json = report.to_json()?;  // JSON (requires the serde feature)
let text = report.to_text();   // for a person`}</code></CodeBlock>

  <p>And it can be queried directly, instead of scraped back out of text:</p>

  <CodeBlock label="Querying a report"><code>{`report.is_valid();                  // no assert failed
report.count_failures();            // how many did
report.with_flag("error").count();  // findings the schema flagged as errors
report.count_fired_rules();         // zero here means NO context matched`}</code></CodeBlock>

  <InsetText>
    <p>
      <code>count_fired_rules()</code> returning zero is the programmatic form of
      the "my schema does nothing" symptom: no rule context matched any node.
      Assert on it in your own tests and a broken schema fails loudly instead of
      passing silently.
    </p>
  </InsetText>
</section>

<Separator label="Section break" />

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Concurrency" heading="Compile once, validate in parallel" level={2} />

  <p><code>Schema</code> is immutable and <code>Send + Sync</code>:</p>

  <CodeBlock label="One schema across threads"><code>{`use std::sync::Arc;

let schema = Arc::new(Schema::from_path("rules.sch")?);

for path in paths {
    let schema = Arc::clone(&schema);
    std::thread::spawn(move || {
        let document = Document::from_path(path)?;
        schema.validate(&document)
    });
}`}</code></CodeBlock>

  <p>
    Within one document, independent patterns can evaluate on separate threads.
    The report is identical either way:
  </p>

  <CodeBlock label="Parallel patterns"><code>{`let options = ValidateOptions::new().with_parallel_patterns(true);
let report = schema.validate_with(&document, &options)?;`}</code></CodeBlock>

  <p>
    Measure before turning it on — on a small document the threads cost more
    than they save. See <a href={specUrl('validation/index.md')}>spec/validation/</a>.
  </p>
</section>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Bounded memory" heading="Streaming validation" level={2} />

  <p>
    For a document too large to comfortably hold fully in memory,{' '}
    <code>validate_streaming</code> validates one repeating record at a
    time — the document element's direct children, e.g.{' '}
    <code>&lt;order&gt;</code> under <code>&lt;orders&gt;</code> — parsed,
    matched, fired, and discarded before the next is parsed:
  </p>

  <CodeBlock label="Streaming from a file"><code>{`let schema = Schema::from_path("rules.sch")?;
schema.streaming_eligible()?; // checked once, before any document is read

let file = std::fs::File::open("orders.xml")?;
let report = schema.validate_streaming(file, &ValidateOptions::new())?;`}</code></CodeBlock>

  <p>
    Use streaming for rules that can evaluate one record in isolation.
    A rule on the wrapper can check its attributes. If it needs to count
    its children, use whole-document validation. The eligibility check
    detects some cross-record dependencies, including sibling axes.
    See the <a href={specUrl('streaming/index.md')}>streaming specification</a>.
  </p>
</section>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Resolvers" heading="Where includes come from" level={2} />

  <p>
    The default resolver reads local files and refuses <code>http:</code> and
    <code>https:</code>. Network access is something an application opts into by
    supplying its own <code>Resolver</code> — which is also how you serve
    includes from memory, from an embedded bundle, or from a database.
  </p>
  <p>
    The default resolver can read any local file a schema or document names.
    For untrusted input use <code>DirectoryResolver</code>, which is confined
    to one directory, or <code>MemoryResolver</code>, which touches no files.
  </p>
  <p>
    <code>cargo run --example embedded_schema</code> in the repo is a worked
    example of exactly that.
  </p>
</section>

<Separator label="Section break" />

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Runnable" heading="Examples in the repo" level={2} />

  <p>Run these in the <code>schematron/</code> directory of a clone:</p>

  <CodeBlock label="Runnable examples"><code>{`cargo run --example validate_file        # the shortest useful program
cargo run --example report_formats --features serde # include JSON
cargo run --example embedded_schema      # includes served from memory
cargo run --example parallel_validation  # one schema, eight threads
cargo run --example streaming_validation # bounded memory, one record at a time
cargo run --example xpath_engine         # the XPath engine on its own`}</code></CodeBlock>

  <p style="margin-top: 2rem;">
    <CallToAction class="button button-primary" href={DOCS_RS}>API documentation on docs.rs</CallToAction>
    <CallToAction class="button button-secondary" href="/cli/">The command line tool</CallToAction>
  </p>
</section>
