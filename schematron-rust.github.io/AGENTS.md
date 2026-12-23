# schematron-rust.github.io — contributor and agent guide

This is the **public site** for the `schematron` crate. It is documentation, not
implementation. See [index.md](index.md) for the human-oriented overview.

## Specification Driven Development

**The `spec/` directory is the source of truth.** 
- Before doing anything read all files inside the `spec/` directory using your file-reading tools.
- Treat all files inside `spec/` as strict requirements. Where any file disagrees with the spec, the spec wins: fix the file, or change the spec on purpose and bring the other files into line in the same commit. 
- Do not improvise structure, style, or citation practice.

## Metadata

- **Package**: schematron-rust.github.io
- **Upstream crate**: <https://github.com/schematron-rust/schematron-rust>
- **Deploys to**: <https://schematron-rust.github.io/>
- **License**: MIT or Apache-2.0 or BSD-3-Clause or GPL-2.0-only or GPL-3.0-only or OGL-UK-3.0 or CC-BY-SA-4.0
- **Contact**: Joel Parker Henderson (joel@joelparkerhenderson.com)
- **Node**: 26+ (`package.json`'s `engines`, `.tool-versions`, and
  `.github/workflows/deploy.yml`'s `node-version` all say so — keep the
  three in step). `@types/node` is pinned to the same major (`^26`); an older
  Node satisfies neither the type declarations nor `pnpm`, which uses a
  regex syntax unsupported before Node 20.

## What this is

A SvelteKit project (`@sveltejs/adapter-static`) that prerenders every route to
static HTML, deployed by GitHub Actions to GitHub Pages. It ships no Rust and
implements nothing: the crate is the product, and this site explains it.

## This directory has a read-only twin

This exact directory is also published as its own top-level repository,
`schematron-rust/schematron-rust.github.io` — GitHub Pages serves an
organisation site only from a repository of that exact name, so it has to
exist. **That repository is derived output, never a second source.** See
[`spec/monorepo-github-pages/`](../spec/monorepo-github-pages/index.md).

- **Edit here**, in the monorepo, at `schematron-rust/schematron-rust.github.io/`.
- **Never edit the sibling repo directly** — commits made there are not
  merged back and are silently discarded the next time this directory is
  published, with no warning. If you find yourself in a checkout whose
  parent directory is *not* the `schematron-rust` monorepo, stop and check
  which repository you are actually in before changing anything.
- **Publishing** means running `make publish` from the monorepo root (see
  the root `Makefile`) — `git subtree split` replays this directory's
  committed history onto a branch and pushes it to the sibling repo, whose
  own `.github/workflows/deploy.yml` then builds and deploys it. This is a
  manual step; nothing publishes the sibling automatically on every commit
  here.

## The single most important rule

**The crate's `spec/` directory is normative; this site is not.**

Every technical claim here — an option, an exit code, a conformance row, the
MSRV, the version — is *copied* from the crate repo. When the two disagree, the
crate is right and this site is stale. Never "fix" a discrepancy by editing the
crate to match the site.

Facts copied from the crate live in exactly two places (with Schema.org JSON-LD entity metadata derived from `src/lib/site.ts`):

- `src/lib/site.ts` — version, MSRV, licence, repo URLs, the `spec/` table of
  contents.
- `src/lib/schema-org.ts` — derives Schema.org JSON-LD entity facts (`WebSite`,
  `SoftwareApplication`, `SoftwareSourceCode`, `WebPage`) from `src/lib/site.ts`,
  plus `FAQPage` entries matching the `<Details>` items on `/` and `/help/`.
- Page-local `const` arrays — the CLI option table in `src/routes/cli/`, the
  conformance table in `src/routes/conformance/`.

Prefer linking to `spec/<file>.md` over restating it. Use the `specUrl()` helper
in `src/lib/site.ts` so the link shape stays in one place.

## Design system

Components come from four Lily Design System packages: the general catalog,
`@lilydesignsystem/svelte-headless`, plus three standalone widgets each
published separately — `@lilydesignsystem/svelte-theme-picker`,
`-text-size-picker`, and `-share-picker` (all live in the header, see
`src/routes/+layout.svelte`). Lily components are **headless**: they render
semantic HTML with correct ARIA and one stable kebab-case class hook each,
and ship no CSS.

- Import components as named exports from the package root, e.g.
  `import { Card } from '@lilydesignsystem/svelte-headless';` — every Lily
  package's `exports` map only exposes `.`, so a deep path like
  `.../components/Card/Card.svelte` does not resolve. One `import { A, B, ... }`
  line per file is the house style; keep it together rather than one import
  per component. The three picker packages are separate npm packages, so they
  need their own import line each — they cannot be folded into the headless
  catalog's import.
- **All** styling lives in `static/assets/style.css`. There are no `<style>`
  blocks in components, and there should not be.
- Adding a Lily component to a page means adding a rule for its class hook to
  that stylesheet, in the "Lily component hooks" section, with the component
  named in a comment.
- Site-local layout classes are prefixed `site-`. Everything else in the
  stylesheet is a Lily hook.
- Prefer a Lily component over hand-written markup when one fits — that is what
  keeps the accessibility contract honest.
- `SharePicker`'s `targets` array (`+layout.svelte`) is real share/compose
  endpoints, not a generic template — each network's URL contract differs
  (LinkedIn's `share-offsite` ignores a title parameter entirely and reads
  the page title from the Open Graph tags in `+layout.svelte`; Bluesky's
  compose intent has one `text` field, not separate url/title; Mastodon is
  federated and has no single endpoint, hence the third-party
  `mastodonshare.com` redirector). Adding a network means reading that
  network's actual share-intent contract, not copying the shape of an
  existing entry.

## Theming

`static/assets/style.css` carries no colour of its own — every custom
property it consumes (`--rust`, `--page-bg`, `--border`, …) comes from
`static/assets/themes/{light,dark}.css`. This is `ThemePicker`'s documented
**attribute-based, multi-stylesheet setup** ("Preloading for zero-flicker
switching" in the package's own `index.md`), not its default single-`<link>`
swap: `src/app.html` links *both* theme files unconditionally, and each one
scopes its rules to `:root[data-theme="light"]` / `:root[data-theme="dark"]`
rather than bare `:root`. Switching is then a `data-theme` attribute change
on `<html>` — no stylesheet swap, no per-switch network request, no wait.
`ThemePicker` still additionally manages its own `<link>` under the hood
(swapping *its* href on every change) — that's redundant once both themes
are preloaded, and an accepted cost of this recipe, not a bug; don't try to
suppress it.

`src/app.html` loads a blocking script, `static/assets/theme-init.js`, that resolves the theme (storage,
then `prefers-color-scheme`) and sets `data-theme` on `<html>` *before* any
stylesheet loads. Without the attribute, **neither** theme's
`[data-theme="…"]` selector matches anything, so no custom properties apply at
all. `app.html` therefore also sets `data-theme="light"` in the HTML, for a
browser that runs no scripts; the script replaces it before the first paint, so
a dark-theme reader sees no flash of light. Keep its `storageKey` value
(`'schematron-theme'`) matching `ThemePicker`'s `storageKey` prop in
`+layout.svelte`, or the two silently stop agreeing.

- **Adding a theme** (a third slug beyond light/dark) means: a new
  `static/assets/themes/<slug>.css` scoped to `:root[data-theme="<slug>"]`
  defining every property below, a new `<link>` for it in `app.html`, the
  slug added to `app.html`'s bootstrap script's resolution and to
  `ThemePicker`'s `themes` array in `+layout.svelte`.
- Both theme files must define the exact same set of custom properties —
  including the structural ones that never change (`--radius`,
  `--content-max`, `--font-sans`, …), since only the active theme file's
  block matches at any moment; there is no fallback stylesheet.
- `--rust`/`--rust-hover` are text/border-role colours; `--button-fill`/
  `--button-fill-hover` are a separate pair for filled surfaces with white
  text on top (`.button-primary`, `.skip-link`). dark.css's `--rust` is
  brightened for legibility as text on a dark page and would fail contrast
  as a fill behind white text, which is why the two pairs don't share values
  there. Don't collapse them back into one without rechecking contrast.
- New colour used anywhere in `style.css` must be a custom property defined
  in both theme files, never a literal hex value — with one deliberate
  exception: `pre` stays a fixed dark "terminal" block in both themes (see
  the comment on that rule).
- Text size (`small`/`medium`/`large`/`x-large`, via `TextSizePicker`) works
  by scaling `html[data-text-size="…"] { font-size: … }`, which rescales
  everything in the site's `rem`-based CSS. No anti-FOUC handling needed:
  the default (`medium`) renders identically to no attribute at all.

## Working rules

- Every route is prerendered. `src/routes/+layout.ts` sets
  `prerender = true` and `trailingSlash = 'always'`; internal links must
  therefore end in `/`.
- Adding a route means four edits: the `+page.svelte`, a `+page.ts` beside it
  (below), the `navLinks` array in `src/routes/+layout.svelte`, and a row in
  `static/sitemap.xml`. Add it to the `PAGES` array in `tests/site.spec.ts`
  too.
- Exactly one `<h1>` per page, inside `.page-header` (or `.hero` on the home
  page). Section headings use Lily's `SectionHeading`.
- **The page title is set once, in `+page.ts`.** Every route's `+page.ts`
  exports a `load` returning `{ title: 'X — schematron' }` — see
  `src/app.d.ts`'s `App.PageData`, which makes `title` a type error to
  forget. `+page.svelte`'s `<svelte:head>` reads it back with
  `<title>{data.title}</title>` (needs `let { data }: { data: PageData } =
  $props();`, imported from `./$types`) rather than repeating the string, and
  `+layout.svelte` reads `page.data.title` to pass to `SharePicker` — so a
  shared page's mailto subject and native-share-sheet title name the actual
  page, not a fixed site name. Don't hardcode a `<title>` string directly in
  a `+page.svelte` again; that's the drift this convention exists to
  prevent. The page summary works the same way: `+page.ts` also returns
  `description`, and `+layout.svelte` writes it once as both
  `<meta name="description">` and `og:description`. Don't add either tag to
  a `+page.svelte`.
- Code samples go in `src/lib/CodeBlock.svelte`, Lily's `CodeBlock` made
  focusable so that a keyboard can scroll it (`import CodeBlock from
  '#lib/CodeBlock.svelte';`). It renders the `<pre>` itself, so
  give it a bare `<code>` child. A caption goes before the block, not inside it
  (its whitespace would be preserved). Put the sample
  in a Svelte expression holding a template literal, so Svelte does not read
  `{` as an expression and so `<` and `>` need no escaping:

  ```svelte
  <CodeBlock label="Validate a document">
    <code>{`schematron --schema rules.sch data.xml`}</code>
  </CodeBlock>
  ```
- Wrap a table in Lily's `ScrollArea` with the class `table-scroll`, for the
  same reason. Give a `WarningCallout` `role="note"`: its default, `alert`,
  interrupts a screen reader, and nothing here changes after loading. The page
  tests check all three.
- `src/routes/404/` becomes `404.html`, which GitHub Pages serves for an unknown
  address. It is not in the navigation, the sitemap or `PAGES`. It can be served
  at any depth, so `vite.config.ts` sets `paths.relative` to `false`.
- No client-side JavaScript beyond what SvelteKit emits, plus the theme
  bootstrap `static/assets/theme-init.js`. The site works with
  scripting disabled; interactive disclosure uses native `<details>` via Lily's
  `Details`.

## Content Security Policy

`vite.config.ts` sets `csp` with `mode: 'hash'`. Every page is prerendered,
so SvelteKit writes the policy into each page as a `<meta http-equiv>` tag and
hashes the inline script it emits to start the app. Consequences:

- **No executable inline `<script>` of your own**, in `app.html` or a
  component: it is not hashed, so the browser refuses it. Put it in a file
  under `static/assets/` and load it with `src` — which is why the theme
  bootstrap is `static/assets/theme-init.js`. Non-executable
  `<script type="application/ld+json">` data blocks (`src/lib/schema-org.ts`)
  are inert JSON data, not executable scripts, and are permitted under
  hash-mode `script-src`.
- **No third-party origin** for scripts, styles, images, fonts or fetches.
  Everything is `'self'`; links to other sites are fine, embeds are not.
- `style-src` keeps `'unsafe-inline'` for the `style="…"` attributes some
  pages use. SvelteKit adds no style hashes while it is there.
- A `<meta>` policy cannot set `frame-ancestors` or reporting; GitHub Pages
  sends no headers we control.

## Gates

```sh
pnpm check      # svelte-check, zero errors
pnpm build      # prerenders every route; a broken internal link fails here
pnpm test       # Playwright: per-page smoke tests and an internal link check
```

`pnpm build` is the strict one: `adapter-static` is configured with
`strict: true`, so a route that fails to prerender is a build failure, not a
warning.

## Deployment

Two steps, not one — see "This directory has a read-only twin" above for
the full picture:

1. **Publish** (manual): `make publish` from the monorepo root pushes this
   directory's committed history to the sibling `schematron-rust.github.io`
   repository.
2. **Deploy** (automatic): that repository's own
   `.github/workflows/deploy.yml` builds on every push to *its* `main` and
   publishes `build/` to GitHub Pages.

A commit landing in the monorepo does not, by itself, deploy anything —
step 1 has to run first.

Because this is an organisation Pages site (`schematron-rust.github.io`), the
base path is `/`. Do not add a `paths.base` to `vite.config.ts` — every
internal link is written root-relative and depends on it.
