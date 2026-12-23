<script lang="ts">
  import { page } from '$app/state';
  import { SkipLink } from '@lilydesignsystem/svelte-headless';
  import { ThemePicker } from '@lilydesignsystem/svelte-theme-picker';
  import { TextSizePicker } from '@lilydesignsystem/svelte-text-size-picker';
  import { SharePicker } from '@lilydesignsystem/svelte-share-picker';
  import { REPO, SITE } from '#lib/site.js';
  import { buildSiteJsonLd, serializeJsonLd } from '#lib/schema-org.js';

  let { children } = $props();

  // Each href builder targets that network's real share/compose endpoint —
  // no tracking pixel, no first-party analytics call. Two networks ignore
  // parameters this list would otherwise pass:
  // - LinkedIn's share-offsite endpoint only ever accepts `url`; a `title`
  //   or `summary` parameter is silently ignored; what LinkedIn shows
  //   instead comes from the target page's own Open Graph tags.
  // - Bluesky's compose intent has one `text` field, not separate
  //   title/url fields, so the URL is folded into it.
  // Mastodon has no single share endpoint — it is federated, so there is
  // no one instance to redirect to. mastodonshare.com exists specifically
  // to bridge that: it asks the visitor for their home instance once,
  // remembers it in a cookie, and redirects there from then on. It is a
  // third-party service, not run by Mastodon or this project.
  const SHARE_TARGETS = [
    {
      id: 'email',
      label: 'Email',
      href: (url: string, title: string) =>
        `mailto:?subject=${encodeURIComponent(title)}&body=${encodeURIComponent(url)}`
    },
    {
      id: 'linkedin',
      label: 'LinkedIn',
      href: (url: string) =>
        `https://www.linkedin.com/sharing/share-offsite/?url=${encodeURIComponent(url)}`
    },
    {
      id: 'mastodon',
      label: 'Mastodon',
      href: (url: string, title: string) =>
        `https://mastodonshare.com/?text=${encodeURIComponent(title)}&url=${encodeURIComponent(url)}`
    },
    {
      id: 'bluesky',
      label: 'Bluesky',
      href: (url: string, title: string) =>
        `https://bsky.app/intent/compose?text=${encodeURIComponent(`${title}\n${url}`)}`
    },
    {
      id: 'reddit',
      label: 'Reddit',
      href: (url: string, title: string) =>
        `https://www.reddit.com/submit?url=${encodeURIComponent(url)}&title=${encodeURIComponent(title)}`
    }
  ];

  type NavLink = { href: string; label: string };
  const navLinks: NavLink[] = [
    { href: '/', label: 'Home' },
    { href: '/why/', label: 'Why' },
    { href: '/tutorial/', label: 'Tutorial' },
    { href: '/example/', label: 'Example' },
    { href: '/library/', label: 'Library' },
    { href: '/cli/', label: 'CLI' },
    { href: '/reports/', label: 'Reports' },
    { href: '/conformance/', label: 'Conformance' },
    { href: '/spec/', label: 'Spec' },
    { href: '/help/', label: 'Help' },
    { href: '/about/', label: 'About' }
  ];

  // Served at any address that does not exist, so it has no address of its own.
  // Not `page.route.id`: in the browser that comes from the address, so it is null.
  const isNotFound = $derived(page.data.notFound === true);

  function isCurrent(href: string): boolean {
    return page.url.pathname === href;
  }
</script>

<svelte:head>
  <meta property="og:type" content="website" />
  <meta property="og:site_name" content="schematron" />
  <meta property="og:title" content={page.data.title} />
  {#if page.data.description}
    <meta name="description" content={page.data.description} />
    <meta property="og:description" content={page.data.description} />
  {/if}
  {#if !isNotFound}
    <meta property="og:url" content={`${SITE}${page.url.pathname}`} />
    <link rel="canonical" href={`${SITE}${page.url.pathname}`} />
    {@html serializeJsonLd(
      buildSiteJsonLd({
        pathname: page.url.pathname,
        title: page.data.title,
        description: page.data.description
      })
    )}
  {/if}
</svelte:head>

<SkipLink href="#main" label="Skip to main content" />

<header class="site-header">
  <div class="site-header-inner">
    <a class="site-brand" href="/" aria-label="schematron home">
      <img class="site-brand-mark" src="/assets/favicon.svg" alt="" aria-hidden="true" />
      <span>schematron</span>
    </a>
    <nav class="site-nav" aria-label="Main">
      {#each navLinks as link (link.href)}
        <a href={link.href} aria-current={isCurrent(link.href) ? 'page' : undefined}>
          {link.label}
        </a>
      {/each}
      <a href={REPO}>GitHub</a>
    </nav>
    <div class="site-controls">
      <ThemePicker
        label="Theme"
        themesUrl="/assets/themes/"
        themes={['light', 'dark']}
        storageKey="schematron-theme"
        detectFromSystem
        sortThemes={false}
      />
      <TextSizePicker
        label="Text size"
        sizes={['small', 'medium', 'large', 'x-large']}
        storageKey="schematron-text-size"
      />
      <SharePicker
        label="Share this page"
        title={page.data.title}
        targets={SHARE_TARGETS}
        copyLabel="Copy link"
        copiedLabel="Link copied"
        copyFailedLabel="Could not copy link"
      />
    </div>
  </div>
</header>

<main id="main" class="site-main">
  {@render children()}
</main>

<footer class="site-footer">
  <div class="site-footer-inner">
    <p>
      schematron — ISO/IEC 19757-3 in pure Rust. MIT, Apache-2.0, BSD-3-Clause,
      GPL-2.0-only, GPL-3.0-only, OGL-UK-3.0, or CC-BY-SA-4.0, at your option.
    </p>
    <div class="site-footer-links">
      <a href={REPO}>GitHub</a>
      <a href="https://crates.io/crates/schematron">crates.io</a>
      <a href="https://docs.rs/schematron">docs.rs</a>
      <a href="/spec/">Specification</a>
      <a href="/roadmap/">Roadmap</a>
      <a href="/about/">About</a>
    </div>
  </div>
</footer>
