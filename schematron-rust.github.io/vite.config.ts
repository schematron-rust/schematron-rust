import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter({
        pages: 'build',
        assets: 'build',
        fallback: '404.html',
        strict: true
      }),
      // Every page is prerendered, so SvelteKit writes this policy into each
      // page as a <meta http-equiv> tag and adds a hash for the inline script
      // it emits to start the app. The theme bootstrap is a file
      // (static/assets/theme-init.js), not inline, so it needs no hash.
      // style-src keeps 'unsafe-inline' for the style attributes some pages
      // use. A <meta> policy cannot carry frame-ancestors; GitHub Pages sends
      // no headers we control. See AGENTS.md's "Content Security Policy".
      csp: {
        mode: 'hash',
        directives: {
          'default-src': ['self'],
          'script-src': ['self'],
          'style-src': ['self', 'unsafe-inline'],
          'img-src': ['self', 'data:'],
          'font-src': ['self'],
          'connect-src': ['self'],
          'object-src': ['none'],
          'base-uri': ['self'],
          'form-action': ['self']
        }
      }
    })
  ]
});
