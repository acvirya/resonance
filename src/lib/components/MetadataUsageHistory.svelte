<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { page } from '$app/state';
  import {
    metadataAi,
    metadataPageSize,
    metadataPrice,
    openChatGptUsage,
  } from '$lib/services/metadata-ai';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import type { MetadataUsage, MetadataUsageRow } from '$lib/types/metadata-ai';
  import { RangeLoader } from '$lib/services/range-loader.svelte';
  import VirtualList from './VirtualList.svelte';

  let {
    revision,
    trackId,
    chatGptConnected,
    ontrack,
  }: {
    revision: number;
    trackId: string | null;
    chatGptConnected: boolean;
    ontrack: (youtubeId: string | null) => void;
  } = $props();
  const rowHeight = 116;
  const result = new RangeLoader<MetadataUsageRow, MetadataUsage>(metadataPageSize);
  let initialized = false;
  let initialScroll = $state(0);
  let title = $state<string>();
  const count = new Intl.NumberFormat('en-US');
  const date = new Intl.DateTimeFormat('en-US', { dateStyle: 'medium', timeStyle: 'short' });

  $effect(() => {
    revision;
    const id = trackId;
    const route = page.url.pathname + page.url.search;
    untrack(() => {
      if (!initialized) initialScroll = pageMemory.get(route).scroll;
      result.reset(
        async (offset) => {
          const { items, total, totals } = await metadataAi.usage(id, offset);
          return { items, total, metadata: totals };
        },
        initialized ? undefined : Math.floor(initialScroll / rowHeight),
      );
      initialized = true;
    });
  });
  $effect(() => {
    if (trackId && !title && result.total) {
      const index = Math.min(result.total - 1, Math.floor(initialScroll / rowHeight));
      title = result.get(index)?.title ?? result.get(0)?.title;
    }
  });
  onDestroy(() => result.stop());
</script>

<section class="min-w-0 space-y-3" aria-label="Metadata usage history" aria-busy={result.pending}>
  {#if trackId}
    <div class="flex flex-wrap items-center gap-3">
      <button class="button-secondary" onclick={() => ontrack(null)}>All tracks</button>
      <h3 class="min-w-0 text-sm font-medium wrap-anywhere">{title ?? trackId}</h3>
    </div>
  {/if}
  {#if result.error}
    <div
      class="sticky top-[var(--page-header-height,0px)] z-20 flex flex-wrap items-center gap-3 bg-zinc-950 py-2"
      role="status"
    >
      <p class="text-sm text-amber-300">{result.error}</p>
      <button class="button-secondary" onclick={() => result.retry()}>Retry loading usage</button>
    </div>
  {/if}
  {#if result.metadata}
    {@const totals = result.metadata}
    <dl class="panel grid grid-cols-2 gap-3 text-sm sm:grid-cols-3 xl:grid-cols-4">
      {#each [['Reported cost', metadataPrice(totals.cost)], ['Input tokens', count.format(totals.promptTokens)], ['Output tokens', count.format(totals.completionTokens)], ['Cached input tokens', count.format(totals.cachedTokens)]] as [label, value] (label)}
        <div class="min-w-0">
          <dt class="text-xs text-zinc-400">{label}</dt>
          <dd class="mt-1 font-medium wrap-anywhere tabular-nums">{value}</dd>
        </div>
      {/each}
    </dl>
  {/if}
  {#if chatGptConnected}
    <button type="button" class="text-sm text-zinc-300 underline" onclick={openChatGptUsage}>
      Manage ChatGPT usage
    </button>
  {/if}
  {#if result.total}
    <VirtualList
      source={result}
      {rowHeight}
      pageScroll
      label="Extraction requests"
      getKey={(item) => item.id}
    >
      {#snippet children(item)}
        <article
          class="grid h-[calc(100%-0.375rem)] min-w-0 content-center gap-1 rounded-xl border border-zinc-800 p-2 sm:grid-cols-[minmax(0,1fr)_auto] sm:gap-3 sm:px-3"
        >
          <div class="min-w-0">
            {#if trackId}
              <p class="truncate text-sm font-medium" title={item.title}>{item.title}</p>
            {:else}
              <button
                class="block w-full truncate text-left text-sm font-medium text-emerald-300 hover:underline"
                title={item.title}
                onclick={() => ontrack(item.youtubeId)}>{item.title}</button
              >
            {/if}
            <p class="truncate text-xs text-zinc-400" title={`${item.model} · ${item.provider}`}>
              {item.model} · {item.provider}
            </p>
            <p class="mt-1 text-xs text-zinc-400">{date.format(item.created)} · {item.status}</p>
          </div>
          <div class="text-xs text-zinc-400 tabular-nums sm:text-right">
            <p class="font-medium text-zinc-200">
              {metadataPrice(item.cost)}
            </p>
            <p class="mt-1">
              {count.format(item.promptTokens)} in · {count.format(item.completionTokens)} out · {count.format(
                item.cachedTokens,
              )} cached
            </p>
          </div>
        </article>
      {/snippet}
    </VirtualList>
  {:else if !result.error}
    <p role="status" class="text-sm text-zinc-400">
      {result.total === null ? 'Loading usage…' : 'No extraction requests recorded.'}
    </p>
  {/if}
</section>
