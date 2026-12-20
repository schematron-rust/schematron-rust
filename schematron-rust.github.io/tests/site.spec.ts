import { test, expect } from '@playwright/test';
import { VERSION } from '../src/lib/site';

// `nav: false` marks a page reachable by cross-link and footer only, so the
// header stays to one row. Such a page has no aria-current link to check.
const PAGES = [
  { path: '/', heading: 'Schematron in pure Rust.' },
  { path: '/why/', heading: 'Why this crate' },
  { path: '/tutorial/', heading: 'Tutorial' },
  { path: '/example/', heading: 'Worked example' },
  { path: '/library/', heading: 'Library' },
  { path: '/cli/', heading: 'Command line' },
  { path: '/reports/', heading: 'Reports' },
  { path: '/conformance/', heading: 'Conformance' },
  { path: '/roadmap/', heading: 'Roadmap', nav: false },
  { path: '/spec/', heading: 'Specification' },
  { path: '/help/', heading: 'Help' },
  { path: '/about/', heading: 'About' }
];

// One visit per route. Each check is a named step with soft assertions, so a
// failure still reports every other check on the same page.
for (const { path, heading, nav = true } of PAGES) {
  test('page: ' + path, async ({ page }) => {
    const pageErrors: string[] = [];
    const cspViolations: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));
    await page.addInitScript(() => {
      document.addEventListener('securitypolicyviolation', (event) => {
        (window as unknown as { __cspViolations?: string[] }).__cspViolations ??= [];
        (window as unknown as { __cspViolations: string[] }).__cspViolations.push(
          `${event.violatedDirective}: ${event.blockedURI}`
        );
      });
    });

    const res = await page.goto(path);

    await test.step('responds with a non-error status', async () => {
      expect(res, 'navigation response').not.toBeNull();
      expect.soft(res!.status(), 'http status').toBeLessThan(400);
    });

    await test.step('renders exactly one H1, with the expected text', async () => {
      const h1 = page.getByRole('heading', { level: 1 });
      await expect.soft(h1).toHaveCount(1);
      await expect.soft(h1).toHaveText(heading);
    });

    if (nav) {
      await test.step('marks its own nav link as the current page', async () => {
        const current = page.locator('.site-nav a[aria-current="page"]');
        await expect.soft(current).toHaveCount(1);
        await expect.soft(current).toHaveAttribute('href', path);
      });
    }

    await test.step('offers a skip link to the main landmark', async () => {
      await expect.soft(page.locator('a.skip-link')).toHaveAttribute('href', '#main');
      await expect.soft(page.locator('main#main')).toHaveCount(1);
    });

    await test.step('has a document title and a meta description', async () => {
      await expect.soft(page).toHaveTitle(/schematron/);
      await expect.soft(page.locator('head meta[name="description"]')).toHaveCount(1);
    });

    await test.step('emits valid Schema.org JSON-LD matching site metadata', async () => {
      const blocks = await page
        .locator('script[type="application/ld+json"]')
        .allTextContents();
      expect.soft(blocks.length, 'JSON-LD script count').toBeGreaterThan(0);
      const parsed = blocks.map((text) => JSON.parse(text) as Record<string, unknown>);
      const siteGraph = parsed.find((doc) => Array.isArray(doc['@graph']));
      expect.soft(siteGraph, 'site entity @graph').toBeDefined();
      expect.soft(siteGraph?.['@context']).toBe('https://schema.org');
      const graph = (siteGraph?.['@graph'] as Array<Record<string, unknown>>) ?? [];
      const software = graph.find((node) => node['@type'] === 'SoftwareApplication');
      expect.soft(software?.softwareVersion).toBe(VERSION);
    });

    await test.step('has zero page errors and zero CSP violations', async () => {
      const recorded = await page.evaluate(
        () => (window as unknown as { __cspViolations?: string[] }).__cspViolations ?? []
      );
      cspViolations.push(...recorded);
      expect.soft(pageErrors, 'page errors').toEqual([]);
      expect.soft(cspViolations, 'CSP violations').toEqual([]);
    });
  });
}

for (const { path, expectedCount } of [
  { path: '/', expectedCount: 5 },
  { path: '/help/', expectedCount: 8 }
]) {
  test(`FAQPage JSON-LD matches <details> count on ${path}`, async ({ page }) => {
    await page.goto(path);
    const detailsCount = await page.locator('details').count();
    expect(detailsCount).toBe(expectedCount);
    const blocks = await page
      .locator('script[type="application/ld+json"]')
      .allTextContents();
    const faq = blocks
      .map((text) => JSON.parse(text) as Record<string, unknown>)
      .find((doc) => doc['@type'] === 'FAQPage');
    expect(faq).toBeDefined();
    expect(faq?.['@context']).toBe('https://schema.org');
    expect((faq?.mainEntity as unknown[])?.length).toBe(detailsCount);
  });
}

test('every page is reachable from the home page', async ({ page }) => {
  await page.goto('/');
  for (const { path, nav = true } of PAGES) {
    if (path === '/') continue;
    await test.step(path, async () => {
      const fromHome = nav
        ? page.locator(`.site-nav a[href="${path}"]`)
        : page.locator(`a[href="${path}"]`);
      await expect.soft(fromHome.first()).toHaveCount(1);
    });
  }
});

test('every internal link resolves to a real page', async ({ page, request }) => {
  const seen = new Set<string>();
  for (const { path } of PAGES) {
    await page.goto(path);
    const hrefs = await page.locator('a[href^="/"]').evaluateAll((nodes) =>
      nodes.map((n) => (n as HTMLAnchorElement).getAttribute('href') ?? '')
    );
    for (const href of hrefs) {
      const target = href.split('#')[0];
      if (!target || seen.has(target)) continue;
      seen.add(target);
      const res = await request.get(target);
      expect(res.status(), 'status for ' + target).toBeLessThan(400);
    }
  }
});
