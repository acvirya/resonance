<script lang="ts">
  import { untrack } from 'svelte';
  import { metadataAi, metadataPageSize, metadataPrice } from '$lib/services/metadata-ai';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import type { MetadataUsagePage } from '$lib/types/metadata-ai';
  import MetadataPagination from './MetadataPagination.svelte';

  let {
    revision,
    trackId,
    ontrack,
  }: {
    revision: number;
    trackId: string | null;
    ontrack: (youtubeId: string | null) => void;
  } = $props();
  const view = untrack(() => pageMemory.get(`metadata:usage:${trackId ?? 'global'}`));
  let result = $state<MetadataUsagePage>();
  let error = $state('');
  let busy = $state(true);
  let title = $derived(result?.items[0]?.title ?? trackId);
  const count = new Intl.NumberFormat();
  const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

  $effect(() => pageMemory.save(view));
  $effect(() => {
    revision;
    const id = trackId;
    const start = view.offset;
    let current = true;
    busy = true;
    void metadataAi
      .usage(id, start)
      .then((page) => {
        if (!current) return;
        if (start && start >= page.total) {
          view.offset = Math.max(
            0,
            Math.floor((page.total - 1) / metadataPageSize) * metadataPageSize,
          );
          return;
        }
        result = page;
        error = '';
      })
      .catch((failure) => {
        if (current) error = String(failure);
      })
      .finally(() => {
        if (current) busy = false;
      });
    return () => {
      current = false;
    };
  });
</script>

<section class="min-w-0 space-y-3" aria-label="Metadata usage history" aria-busy={busy}>
  {#if trackId}
    <div class="flex flex-wrap items-center gap-3">
      <button class="button-secondary" onclick={() => ontrack(null)}>All tracks</button>
      <h3 class="min-w-0 text-sm font-medium wrap-anywhere">{title}</h3>
    </div>
  {/if}
  {#if error}<p role="status" class="text-sm text-amber-300">{error}</p>{/if}
  {#if result}
    <dl class="panel grid grid-cols-2 gap-3 text-sm sm:grid-cols-3 xl:grid-cols-5">
      {#each [['OpenRouter cost reported', metadataPrice(result.totals.cost)], ...(result.totals.tavilyCredits ? [['Tavily credits (historical)', count.format(result.totals.tavilyCredits)]] : []), ['Input tokens', count.format(result.totals.promptTokens)], ['Output tokens', count.format(result.totals.completionTokens)], ['Cached input tokens', count.format(result.totals.cachedTokens)]] as [label, value] (label)}
        <div class="min-w-0">
          <dt class="text-xs text-zinc-400">{label}</dt>
          <dd class="mt-1 font-medium wrap-anywhere tabular-nums">{value}</dd>
        </div>
      {/each}
    </dl>
    {#each result.items as item (item.id)}
      <article
        class="grid min-w-0 gap-2 rounded-xl border border-zinc-800 p-3 sm:grid-cols-[minmax(0,1fr)_auto]"
      >
        <div class="min-w-0">
          {#if trackId}
            <p class="text-sm font-medium wrap-anywhere">{item.title}</p>
          {:else}
            <button
              class="min-h-9 text-left text-sm font-medium wrap-anywhere text-emerald-300 hover:underline"
              onclick={() => ontrack(item.youtubeId)}>{item.title}</button
            >
          {/if}
          <p class="text-xs wrap-anywhere text-zinc-400">{item.model} · {item.provider}</p>
          <p class="mt-1 text-xs text-zinc-400">{date.format(item.created)} · {item.status}</p>
        </div>
        <div class="text-xs text-zinc-400 tabular-nums sm:text-right">
          <p class="font-medium text-zinc-200">
            {metadataPrice(item.cost)}{#if item.tavilyCredits}
              · {count.format(item.tavilyCredits)} Tavily credits{/if}
          </p>
          <p class="mt-1">
            {count.format(item.promptTokens)} in · {count.format(item.completionTokens)} out · {count.format(
              item.cachedTokens,
            )} cached
          </p>
        </div>
      </article>
    {:else}
      <p class="text-sm text-zinc-400">No extraction requests recorded.</p>
    {/each}
    <MetadataPagination
      offset={view.offset}
      total={result.total}
      {busy}
      onchange={(next) => (view.offset = next)}
    />
  {:else if !error}
    <p role="status" class="text-sm text-zinc-400">Loading usage…</p>
  {/if}
</section>
