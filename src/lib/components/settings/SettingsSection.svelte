<script lang="ts">
  import { ChevronDown } from 'lucide-svelte';
  import type { Snippet } from 'svelte';

  let {
    target,
    summary,
    expanded = false,
    title,
    description,
    label,
    children,
  }: {
    target?: string;
    summary?: string;
    expanded?: boolean;
    title: string;
    description?: string;
    label?: string;
    children?: Snippet;
  } = $props();
  let open = $state(false);
  $effect(() => {
    if (expanded) open = true;
  });
  const headingId = $props.id();
</script>

<section id={target} aria-label={label} aria-labelledby={label ? undefined : headingId}
  class="min-w-0 rounded-xl border border-zinc-800 bg-zinc-900/35">
  {#if summary !== undefined}
    <details class="group" bind:open>
      <summary class="flex cursor-pointer list-none items-center gap-3 rounded-xl px-4 py-3 hover:bg-zinc-800/40">
        <span class="min-w-0 grow">
          <span id={headingId} class="block text-sm font-semibold">{title}</span>
          <span class="block text-xs text-zinc-400">{summary}</span>
        </span>
        <ChevronDown class="size-4 shrink-0 text-zinc-400 group-open:rotate-180" />
      </summary>
      <div class="space-y-4 border-t border-zinc-800 p-4">
        {#if description}<p class="text-sm text-zinc-400">{description}</p>{/if}
        {@render children?.()}
      </div>
    </details>
  {:else}
    <div class="space-y-4 p-4">
      <h2 id={headingId} class="text-base font-semibold">{title}</h2>
      {#if description}<p class="text-sm text-zinc-400">{description}</p>{/if}
      {@render children?.()}
    </div>
  {/if}
</section>
