<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title,
    description,
    label,
    children,
  }: {
    title: string;
    description?: string;
    label?: string;
    children?: Snippet;
  } = $props();
  const headingId = $props.id();
</script>

<section
  aria-label={label}
  aria-labelledby={label ? undefined : headingId}
  class="mb-4 min-w-0 space-y-5 rounded-xl border border-zinc-800 bg-zinc-900/40 p-4 sm:p-6"
>
  <div class="space-y-1.5">
    <h2 id={headingId} class="text-base font-semibold text-zinc-100">{title}</h2>
    {#if description}<p class="text-sm leading-relaxed text-zinc-400">{description}</p>{/if}
  </div>
  {@render children?.()}
</section>
