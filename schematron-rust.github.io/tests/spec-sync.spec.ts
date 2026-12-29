import { test, expect } from '@playwright/test';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { SPEC_DOCS, VERSION, MSRV, LICENSE, SITE } from '../src/lib/site';

// `site.ts` copies the crate's specification table of contents, and nothing
// checked that the copy was still true. The crate enforces its own index with
// `every_spec_document_is_linked_from_the_index`, but it knows nothing about
// this site, so drift here is invisible: the page just lists the wrong set.
const CRATE_SPEC = fileURLToPath(new URL('../../schematron/spec', import.meta.url));
const CRATE_MANIFEST = fileURLToPath(new URL('../../schematron/Cargo.toml', import.meta.url));

test.describe('SPEC_DOCS matches the crate', () => {
  // The site is published as a standalone repo split out of the monorepo, and
  // the crate is not beside it there. The check is meaningful exactly where
  // the two live together — which is also where the drift gets introduced.
  test.skip(!existsSync(CRATE_SPEC), 'crate not present; running outside the monorepo');

  test('lists every spec document, and only documents that exist', () => {
    const onDisk = readdirSync(CRATE_SPEC, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => `${entry.name}/index.md`)
      .concat('index.md')
      .sort();
    const listed = SPEC_DOCS.map((doc) => doc.file).sort();
    expect(listed).toEqual(onDisk);
  });

  test('all three strict invoice transcripts match the CLI spec', async ({ page }) => {
    // The CLI integration test checks this transcript against the actual binary.
    const spec = readFileSync(`${CRATE_SPEC}/cli/index.md`, 'utf8').replaceAll('\r\n', '\n');
    const transcript = spec.match(/^```console\n(\$ schematron -s examples\/invoice\.sch [\s\S]*?)\n```/m)?.[1];
    expect(transcript).toBeDefined();
    for (const [route, label] of [
      ['/cli/', 'Example text report'],
      ['/example/', 'Validate under the strict phase'],
      ['/reports/', 'Text output']
    ]) {
      await page.goto(route);
      expect(await page.getByLabel(label, { exact: true }).textContent(), route).toBe(transcript);
    }
  });
});

test('the advertised version, MSRV, and license match the crate manifest', () => {
  test.skip(!existsSync(CRATE_MANIFEST), 'crate not present; running outside the monorepo');
  const manifest = readFileSync(CRATE_MANIFEST, 'utf8');
  const version = manifest.match(/^version = "([^"]+)"/m)?.[1];
  const msrv = manifest.match(/^rust-version = "([^"]+)"/m)?.[1];
  const license = manifest.match(/^license = "([^"]+)"/m)?.[1];
  expect(VERSION).toBe(version);
  expect(MSRV).toBe(msrv);
  expect(LICENSE).toBe(license);
});

test('the tutorial runs its last command where the command is', () => {
  test.skip(!existsSync(CRATE_MANIFEST), 'crate not present; running outside the monorepo');
  const tutorial = readFileSync(
    new URL('../src/routes/tutorial/+page.svelte', import.meta.url),
    'utf8'
  );
  // The clone is named schematron-rust, so what follows is a path in it.
  const [, directory, schema, document] =
    tutorial.match(/^cd schematron-rust(\S*)\ncargo run -- -s (\S+) .* (\S+\.xml)/m) ?? [];
  expect(schema, 'the command in the tutorial').toBeDefined();
  const root = fileURLToPath(new URL(`../..${directory}/`, import.meta.url));
  expect(readFileSync(`${root}Cargo.toml`, 'utf8')).toContain('[[bin]]');
  for (const path of [schema, document]) expect(existsSync(root + path), path).toBe(true);
});

// llms.txt and llms.json exist twice: repo-relative at the monorepo root, and
// with absolute links in static/ for the site (spec/llms-json-and-llms-txt/).
// That is four hand-kept files saying one thing, so check that they do.
const STATIC_DIR = fileURLToPath(new URL('../static', import.meta.url));
const ROUTES_DIR = fileURLToPath(new URL('../src/routes', import.meta.url));
const MONOREPO_ROOT = fileURLToPath(new URL('../..', import.meta.url));
const ROOT_LLMS_TXT = fileURLToPath(new URL('../../llms.txt', import.meta.url));
const BLOB = 'https://github.com/schematron-rust/schematron-rust/blob/main/';

type LlmsLink = { title: string; url: string; description?: string };
type LlmsSection = { title: string; links: LlmsLink[] };
type LlmsJson = {
  license: string;
  package: Record<string, string>;
  sections: LlmsSection[];
  [key: string]: unknown;
};

function readLlms(dir: string): { txt: string; json: LlmsJson; jsonText: string } {
  const txt = readFileSync(`${dir}/llms.txt`, 'utf8');
  const jsonText = readFileSync(`${dir}/llms.json`, 'utf8');
  return { txt, json: JSON.parse(jsonText) as LlmsJson, jsonText };
}

/** The `## ` sections of llms.txt, each with its `- [title](url)` links in order. */
function txtSections(txt: string): LlmsSection[] {
  const sections: LlmsSection[] = [];
  for (const line of txt.split('\n')) {
    const heading = line.match(/^## (.+)$/);
    if (heading) {
      sections.push({ title: heading[1], links: [] });
      continue;
    }
    const link = line.match(/^- \[([^\]]+)\]\(([^)]+)\)/);
    if (link && sections.length > 0) sections.at(-1)!.links.push({ title: link[1], url: link[2] });
  }
  return sections;
}

const pairs = (links: LlmsLink[]) => links.map((link) => `${link.title} -> ${link.url}`);

function expectTxtAndJsonAgree(txt: string, json: LlmsJson) {
  const fromTxt = txtSections(txt);
  // The txt headings may carry a parenthetical the json title does not.
  expect(fromTxt.map((s) => s.title.replace(/ \(.*\)$/, ''))).toEqual(json.sections.map((s) => s.title));
  const packageUrls = new Set(Object.values(json.package));
  json.sections.forEach((section, index) => {
    // The txt may add links the json keeps in `package` (crates.io,
    // docs.rs); every other link must be in both, in the same order.
    const txtLinks = fromTxt[index].links.filter((link) => !packageUrls.has(link.url));
    expect(pairs(txtLinks), `section "${section.title}"`).toEqual(pairs(section.links));
  });
}

test.describe('llms.txt and llms.json', () => {
  test('the site copies are under 40k bytes and the txt and json agree', () => {
    const { txt, json, jsonText } = readLlms(STATIC_DIR);
    expect(Buffer.byteLength(txt)).toBeLessThan(40_000);
    expect(Buffer.byteLength(jsonText)).toBeLessThan(40_000);
    expectTxtAndJsonAgree(txt, json);
    expect(json.license).toBe(LICENSE);
  });

  test('the site copies link only absolute URLs, and every site URL is a route', () => {
    const { json } = readLlms(STATIC_DIR);
    for (const link of json.sections.flatMap((s) => s.links)) {
      expect(link.url, link.title).toMatch(/^https:\/\//);
      if (link.url.startsWith(`${SITE}/`)) {
        const route = link.url.slice(SITE.length + 1).replace(/\/$/, '');
        expect(existsSync(`${ROUTES_DIR}/${route}/+page.svelte`), link.url).toBe(true);
      }
    }
  });

  test.describe('against the monorepo root', () => {
    test.skip(!existsSync(ROOT_LLMS_TXT), 'monorepo root not present; running outside the monorepo');

    test('the root copies agree with each other and every relative link exists', () => {
      const { txt, json } = readLlms(MONOREPO_ROOT);
      expectTxtAndJsonAgree(txt, json);
      for (const link of json.sections.flatMap((s) => s.links)) {
        if (/^https?:/.test(link.url)) continue;
        expect(existsSync(`${MONOREPO_ROOT}/${link.url}`), link.url).toBe(true);
      }
    });

    test('the site copies are the root copies with absolute links', () => {
      const root = readLlms(MONOREPO_ROOT);
      const site = readLlms(STATIC_DIR);
      const absolute = (url: string) => (/^https?:/.test(url) ? url : BLOB + url);
      expect(site.txt).toBe(root.txt.replace(/\]\((?!https?:)([^)]+)\)/g, (_, url) => `](${BLOB}${url})`));
      const { canonical_source, ...siteRest } = site.json;
      expect(canonical_source).toBe(`${BLOB}llms.json`);
      expect(siteRest).toEqual({
        ...root.json,
        sections: root.json.sections.map((section) => ({
          ...section,
          links: section.links.map((link) => ({ ...link, url: absolute(link.url) }))
        }))
      });
    });

    test('the specification section lists every crate spec document', () => {
      test.skip(!existsSync(CRATE_SPEC), 'crate not present');
      const { json } = readLlms(MONOREPO_ROOT);
      const spec = json.sections.find((s) => s.title === 'Specification');
      const listed = spec!.links.map((link) => link.url.replace(/^schematron\/spec\//, '')).sort();
      expect(listed).toEqual(SPEC_DOCS.map((doc) => doc.file).filter((file) => !file.startsWith('rust-msrv')).sort());
    });
  });
});
