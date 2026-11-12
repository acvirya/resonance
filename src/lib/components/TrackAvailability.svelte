<script lang="ts">
  import { Check, Library } from 'lucide-svelte';
  import type { Track } from '$lib/types/music';
  import { library } from '$lib/stores/library.svelte';

  let { track }: { track: Track } = $props();
  const saved = $derived(library.snapshot(track));
  const label = $derived(saved.downloaded ? 'Available offline' : 'In Collections');
</script>

{#if saved.downloaded || saved.inLibrary}
  <span
    role="img"
    aria-label={label}
    title={saved.downloaded ? 'Available offline · In Collections' : label}
    class="pointer-events-none mt-0.5 inline-flex size-2.5 shrink-0 items-center text-zinc-400"
  >
    {#if saved.downloaded}
      <Check class="size-2.5" aria-hidden="true" />
    {:else}
      <Library class="size-2.5" aria-hidden="true" />
    {/if}
  </span>
{/if}
