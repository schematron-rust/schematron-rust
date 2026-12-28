<script lang="ts">
  import { Table, ScrollArea, Alert, Separator, CallToAction, SectionHeading, TableHead, TableBody, TableRow, TableTH, TableTD } from '@lilydesignsystem/svelte-headless';
  import CodeBlock from '#lib/CodeBlock.svelte';
  import { REPO, VERSION, specUrl } from '#lib/site.js';
  import type { PageData } from './$types';

  let { data }: { data: PageData } = $props();

  type Option = { flag: string; description: string };

  const OPTIONS: Option[] = [
    { flag: '-s, --schema <PATH>', description: 'Schematron schema file. Required.' },
    { flag: '[DOCUMENT]...', description: 'XML documents to validate. "-" reads stdin.' },
    { flag: '-p, --phase <NAME>', description: 'Phase to run. #ALL, #DEFAULT, or a phase id.' },
    { flag: '-f, --format <FMT>', description: 'text (default), svrl, or json.' },
    { flag: '-o, --output <PATH>', description: 'Write the report here instead of stdout.' },
    { flag: '--flag <FLAG>', description: 'Report only assertions with this flag. Repeatable. Assertions with no flag are left out.' },
    { flag: '--max-failures <N>', description: 'Stop after N failed assertions. With --flag, only failed assertions carrying one of those flags count. Evaluation is then sequential, so the run stops as early as it can.' },
    { flag: '--parallel', description: 'Evaluate patterns on separate threads. The report is unchanged. Ignored when --max-failures is given.' },
    { flag: '--stream', description: 'Validate one repeating record at a time, in bounded memory. Refused, naming why, unless the schema and document qualify. Cannot combine with --parallel.' },
    { flag: '--svrl-findings-only', description: 'Omit fired-rule events from SVRL.' },
    { flag: '--allow-unknown-query-binding', description: 'Compile an unsupported binding (xpath31 and later) anyway, best effort.' },
    { flag: '--list-phases', description: "Print the schema's phases and exit." },
    { flag: '--explain', description: 'Print the compiled schema: patterns, rules, contexts, tests.' },
    { flag: '--lint', description: 'Check the schema for likely mistakes and exit.' },
    { flag: '--portability', description: 'Report constructs other processors treat differently, and exit.' },
    { flag: '-q, --quiet', description: 'Suppress the report; use the exit code only.' },
    { flag: '-v, --verbose', description: 'Show the test and rule behind each finding, and rules that fired without finding anything.' }
  ];

  type ExitCode = { code: string; meaning: string };

  const EXIT_CODES: ExitCode[] = [
    { code: '0', meaning: 'Every document valid — no failed assertions; or, with --lint, no lints.' },
    { code: '1', meaning: 'At least one failed assertion; or, with --lint, at least one lint.' },
    { code: '2', meaning: 'Usage error — bad arguments.' },
    { code: '3', meaning: 'Schema error — the schema could not be compiled.' },
    { code: '4', meaning: 'Document error — an input document could not be parsed.' }
  ];
</script>

<svelte:head>
  <title>{data.title}</title>
</svelte:head>

<div class="page-header">
  <h1>Command line</h1>
  <p>
    The binary is a thin shell over the library. The authoritative reference is
    <a href={specUrl('cli/index.md')}>spec/cli/</a>.
  </p>
</div>

<section class="section prose">
  <h2 id="install">Install</h2>
  <CodeBlock label="Install with Cargo"><code>{`# Rust, any platform
cargo install schematron-cli`}</code></CodeBlock>
  <CodeBlock label="Install with Homebrew on macOS or Linux"><code>{`# Homebrew, on macOS and Linux
brew install schematron-rust/tap/schematron`}</code></CodeBlock>
  <CodeBlock label="Install with APT on Debian or Ubuntu"><code>{`# Debian and Ubuntu (amd64 and arm64)
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://schematron-rust.github.io/apt/schematron.asc | sudo tee /etc/apt/keyrings/schematron.asc >/dev/null
sudo chmod 644 /etc/apt/keyrings/schematron.asc

cat <<SOURCES | sudo tee /etc/apt/sources.list.d/schematron.sources >/dev/null
Types: deb
URIs: https://schematron-rust.github.io/apt
Suites: ./
Signed-By: /etc/apt/keyrings/schematron.asc
SOURCES

sudo apt update
sudo apt install schematron`}</code></CodeBlock>
  <p>
    The <a href="https://schematron-rust.github.io/apt/">APT repository</a> serves static
    <code>amd64</code> and <code>arm64</code> packages signed with OpenPGP Ed25519 key
    <code>82BF111F447042D14B08AF68D2724C1A0E3153FD</code>.
  </p>
  <CodeBlock label="Install with winget on Windows"><code>{`# winget, on Windows
winget install schematron`}</code></CodeBlock>
  <p>
    The winget package is waiting for
    <a href="https://github.com/microsoft/winget-pkgs/pull/515173">Microsoft's review</a>. Until that
    is done, Windows users can use Cargo or download a zip from the
    <a href="https://github.com/schematron-rust/schematron-rust/releases/latest">latest release</a>.
  </p>

  <CodeBlock label="Build and run with rootless Podman"><code>{`# Rootless Podman (static FROM scratch image, non-root 65532:65532)
make container-build
podman run --rm --network=none --read-only --cap-drop=ALL \\
  --security-opt=no-new-privileges --user 65532:65532 \\
  -v "$PWD:/work:ro" localhost/schematron-rust/schematron:${VERSION} \\
  -s /work/rules.sch /work/data.xml`}</code></CodeBlock>
  <p>
    See the
    <a href={REPO + '/blob/main/spec/containerization-with-podman/index.md'}>Podman containerization policy</a>
    for offline rebuilds, Trivy scanning, SBOM and SLSA provenance generation, and OpenSSH bundle verification.
  </p>

  <CodeBlock label="Synopsis"><code>{`schematron [OPTIONS] --schema <SCHEMA> [DOCUMENT]...
schematron fake [OPTIONS] --schema <SCHEMA>`}</code></CodeBlock>
</section>

<section class="section">
  <SectionHeading class="section-heading-start" eyebrow="Reference" heading="Options" level={2} />

  <ScrollArea class="table-scroll" label="Command line options, scrollable">
    <Table label="Command line options">
      <TableHead>
        <TableRow>
          <TableTH>Option</TableTH>
          <TableTH>Description</TableTH>
        </TableRow>
      </TableHead>
      <TableBody>
        {#each OPTIONS as option (option.flag)}
          <TableRow>
            <TableTH scope="row"><code>{option.flag}</code></TableTH>
            <TableTD>{option.description}</TableTD>
          </TableRow>
        {/each}
      </TableBody>
    </Table>
  </ScrollArea>

  <div class="prose">
    <Alert type="info" role="status" heading="There is no network flag.">
      <p>
        The tool never fetches over the network. Vendor the included schema next
        to the one that includes it, or use the library with your own
        <code>Resolver</code>.
      </p>
    </Alert>
  </div>
</section>

<section class="section">
  <SectionHeading class="section-heading-start" eyebrow="Reference" heading="Exit codes" level={2} />

  <ScrollArea class="table-scroll" label="Exit codes, scrollable">
    <Table label="Exit codes">
      <TableHead>
        <TableRow>
          <TableTH>Code</TableTH>
          <TableTH>Meaning</TableTH>
        </TableRow>
      </TableHead>
      <TableBody>
        {#each EXIT_CODES as exit (exit.code)}
          <TableRow>
            <TableTH scope="row"><code>{exit.code}</code></TableTH>
            <TableTD>{exit.meaning}</TableTD>
          </TableRow>
        {/each}
      </TableBody>
    </Table>
  </ScrollArea>

  <div class="prose">
    <p>
      Successful reports never affect the exit code by themselves.
      <code>--flag</code> filters what is <em>reported</em>, and therefore also
      what is counted for the exit code, so <code>--flag error</code> fails only
      on errors. It leaves out assertions that have no flag, and says how many of
      those failed.
    </p>
    <p>
      With several documents, one that cannot be checked does not stop the run.
      The exit code is the highest that applies.
    </p>
  </div>
</section>

<Separator label="Section break" />

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Test fixtures" heading="Fake documents" level={2} />

  <p>
    <code>schematron fake</code> writes XML documents that satisfy a schema.
    Every document it writes has been validated against that schema. It works by
    trial, so it can fail on a satisfiable schema, especially one that uses
    <code>matches()</code>, <code>key()</code>, <code>id()</code> or
    <code>document()</code>; it then says what still fails and writes nothing.
  </p>

  <CodeBlock label="Generate documents"><code>{`schematron fake -s rules.sch                              # one document
schematron fake -s rules.sch -p strict -o sample.xml      # one phase
schematron fake -s rules.sch -n 100 --output-dir fixtures # many
schematron fake -s rules.sch --seed 7                     # repeat a run exactly`}</code></CodeBlock>

  <p>
    Each run is different: it takes a random seed and prints it on standard
    error. Give that number to <code>--seed</code> to get the same documents
    again.
  </p>
</section>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Output" heading="Text output" level={2} />

  <p>
    The first column is the finding's <code>@flag</code> when the schema sets
    one, and otherwise <code>error</code> for a failed assertion or
    <code>report</code> for a successful report.
  </p>

  <CodeBlock label="Example text report"><code>{`examples/invoice-bad.xml:
  error    /invoice[1]
           An invoice must have an id.
  error    /invoice[1]/line[1]
           Quantity must be positive, but is -2.
           - Quantity is the number of units ordered. It must be a positive number.
  warning  /invoice[1]
           Total is 99.00 but the lines plus tax come to 18.
  3 findings: 3 failed asserts, 0 reports`}</code></CodeBlock>

  <p>
    Lines beginning <code>-</code> are diagnostics. <code>--verbose</code> adds
    the <code>test:</code> and <code>rule:</code> behind each finding, which is
    how you find out why a rule fired — or, when the list of fired rules is
    empty, that none did.
  </p>
</section>

<section class="section prose">
  <SectionHeading class="section-heading-start" eyebrow="Recipes" heading="Examples" level={2} />

  <CodeBlock label="Common invocations"><code>{`# Validate one document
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
schematron -s rules.sch --verbose --phase '#ALL' data.xml`}</code></CodeBlock>

  <p style="margin-top: 2rem;">
    <CallToAction class="button button-primary" href="/help/">Diagnosing a schema that does nothing</CallToAction>
    <CallToAction class="button button-secondary" href={specUrl('cli/index.md')}>spec/cli/</CallToAction>
  </p>
</section>
