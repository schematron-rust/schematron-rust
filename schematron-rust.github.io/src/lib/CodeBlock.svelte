<script lang="ts">
  // Lily's CodeBlock, made focusable: a long line scrolls sideways, and without
  // focus a keyboard cannot scroll it in every browser. Whether a block scrolls
  // depends on the window and text size, so every block takes focus.
  import type { ComponentProps } from 'svelte';
  import { CodeBlock } from '@lilydesignsystem/svelte-headless';

  let props: ComponentProps<typeof CodeBlock> = $props();
</script>

<CodeBlock tabindex={0} {...props} />
