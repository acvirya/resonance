<script lang="ts">
  import { Music2 } from 'lucide-svelte';
  import type { Snippet } from 'svelte';
  let { title, description, children }: { title: string; description: string; children?: Snippet } =
    $props();
</script>

<div
  class="flex min-h-56 flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 px-5 py-10 text-center"
>
  <div class="mb-4 rounded-2xl bg-emerald-400/10 p-3 text-emerald-400">
    <Music2 class="h-6 w-6" />
  </div>
  <h3 class="text-base font-semibold text-zinc-100">{title}</h3>
  <p class="mt-2 max-w-sm text-sm leading-relaxed text-zinc-400">{description}</p>
  {#if children}<div class="mt-5">{@render children()}</div>{/if}
</div>
