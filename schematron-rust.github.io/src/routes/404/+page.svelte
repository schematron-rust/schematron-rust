<script lang="ts">
  import { REPO } from '#lib/site.js';
  import type { PageData } from './$types';

  let { data }: { data: PageData } = $props();
</script>

<svelte:head>
  <title>{data.title}</title>
  <meta name="robots" content="noindex" />
</svelte:head>

<div class="page-header">
  <h1>Page not found</h1>
  <p>There is no page at this address. It may have moved, or the link may be wrong.</p>
</div>

<section class="section prose">
  <ul>
    <li><a href="/">Home</a>: what the crate is, and the quick start</li>
    <li><a href="/tutorial/">Tutorial</a>: Schematron from one rule to a real schema</li>
    <li><a href="/spec/">Specification</a>: a map of the documents that define the crate</li>
    <li><a href="/help/">Help</a>: a schema that does nothing, and common questions</li>
  </ul>
  <p>If a link on this site brought you here, please <a href={`${REPO}/issues`}>report it</a>.</p>
</section>
