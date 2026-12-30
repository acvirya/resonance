<script lang="ts">
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';
  import { recordError } from '$lib/services/error-log';
  import { onMount } from 'svelte';
  import type { Track } from '$lib/types/music';
  import HomeTracks from '$lib/recommendation/HomeTracks.svelte';
  import LoadMore from '$lib/components/LoadMore.svelte';

  const PAGE_SIZE = 24;

  interface Upload { track: Track; channelName: string; publishedAt: number }
  interface News {
    uploads: Upload[];
    subscribed: boolean;
    checking: boolean;
    unavailable: boolean;
    hasMore: boolean;
  }

  let { subscribed = $bindable(false) }: { subscribed?: boolean } = $props();
  let news = $state<News>();
  let loading = $state(false);
  let error = $state('');
  let version = 0;
  let limit = PAGE_SIZE;

  async function refresh() {
    const request = ++version;
    loading = true;
    error = '';
    try {
      // A single snapshot keeps the visible pages coherent when uploads or filters change.
      const next = await invoke<News>('subscription_news', { offset: 0, limit });
      if (request !== version) return;
      news = next;
      subscribed = next.subscribed;
    } catch (cause) {
      if (request === version) error = String(cause);
    } finally {
      if (request === version) loading = false;
    }
  }

  function loadMore() {
    if (!error) limit += PAGE_SIZE;
    void refresh();
  }

  onMount(() => {
    if (!isTauri()) return;
    let active = true;
    const reload = () => {
      if (active) void refresh();
    };
    const stop = subscribeWithRetry(() => listen('subscription-news-updated', reload), {
      onReady: reload,
      onError: (error) => {
        recordError('Subscription news', error);
        reload();
      },
    });
    return () => {
      active = false;
      ++version;
      stop();
    };
  });

  const dateFormat = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' });
  const items = $derived((news?.uploads ?? []).map(({ track, channelName, publishedAt }) => ({
    track,
    reason: channelName,
    date: dateFormat.format(publishedAt),
  })));
</script>

{#if news?.subscribed || error}
  {#if items.length}
    <HomeTracks title="Subscription News" {items} subscription />
  {:else}
    <section aria-label="Subscription News" class="space-y-1.5">
      <h3 class="text-xl font-semibold tracking-tight">Subscription News</h3>
      {#if !error}
        <p role="status" class="text-sm text-zinc-400">
          {news?.checking ? 'Checking for new uploads\u2026' : news?.unavailable
            ? 'Some channels could not be checked. Resonance will retry automatically.'
            : 'No uploads match your filters in the last 30 days.'}
        </p>
      {/if}
    </section>
  {/if}
  {#if news?.hasMore}
    <LoadMore {loading} {error} onclick={loadMore} />
  {:else if error}
    <p role="status" class="text-sm text-amber-300">{error}</p>
    <button type="button" class="button-secondary" onclick={() => void refresh()}>Retry subscription news</button>
  {/if}
{/if}
