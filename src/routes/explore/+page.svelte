<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { onMount, untrack } from 'svelte';
  import { online } from '$lib/stores/online.svelte';
  import { artistSearch } from '$lib/stores/artist-search.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import ArtistResults from './ArtistResults.svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import type { OnlineArtist } from '$lib/stores/artist-search.svelte';
  import { History, LoaderCircle, Search, X } from 'lucide-svelte';
  import LoadMore from '$lib/components/LoadMore.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import { resetPageScroll } from '$lib/services/page-scroll';

  const historyKey = 'resonance.explore.history';
  let history = $state<string[]>([]);
  let channels = $state<OnlineArtist[]>([]);
  const subscribed = $derived(new Set(channels.map(channel => channel.id)));
  onMount(() => {
    try {
      const data = JSON.parse(localStorage.getItem(historyKey) ?? '[]');
      if (Array.isArray(data)) history = data.filter(item => typeof item === 'string' && item.trim()).slice(0, 8);
    } catch { /* Storage may be unavailable. */ }
    if (isTauri()) {
      void invoke<{ channelId: string; name: string }[]>('subscription_channels').then(items => {
        channels = items.map(({ channelId: id, name }) => ({
          id, name, avatarUrl: artistSearch.results.find(item => item.id === id)?.avatarUrl ?? null, source: 'youtube',
        }));
      }).catch(() => {});
    }
  });

  function saveHistory(items: string[]) {
    history = items;
    try { localStorage.setItem(historyKey, JSON.stringify(items)); }
    catch { /* Keep the current session usable. */ }
  }

  const tabs = ['tracks', 'artists'] as const;
  type Tab = (typeof tabs)[number];
  const view = pageMemory.get('/explore');
  const submitted = pageMemory.get('/explore:submitted');
  const tab = $derived(page.url.searchParams.get('tab') === 'artists' ? 'artists' : 'tracks');
  const active = $derived(tab === 'artists' ? artistSearch : online);

  $effect(() => pageMemory.save(view));
  $effect(() => pageMemory.save(submitted));
  $effect(() => {
    const query = submitted.search;
    const result = active;
    untrack(() => {
      if (query && result.query !== query) void result.search(query);
    });
  });
  $effect(() => {
    if (tab === 'artists' && artistSearch.query === submitted.search && artistSearch.error)
      toasts.show(artistSearch.error);
  });

  function selectTab(next: Tab) {
    if (next === tab) return;
    const url = new URL(page.url);
    if (next === 'artists') url.searchParams.set('tab', 'artists');
    else url.searchParams.delete('tab');
    void goto(url, { keepFocus: true, noScroll: true, replaceState: true });
  }

  function tabKey(event: KeyboardEvent) {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const next =
      event.key === 'Home'
        ? 'tracks'
        : event.key === 'End'
          ? 'artists'
          : tab === 'artists'
            ? 'tracks'
            : 'artists';
    selectTab(next);
    document.getElementById(`explore-tab-${next}`)?.focus();
  }

  function submit() {
    const query = view.search.trim();
    if (!query) return;
    saveHistory([query, ...history.filter(item => item.toLowerCase() !== query.toLowerCase())].slice(0, 8));
    resetPageScroll(page.url);
    if (query === submitted.search) void active.search(query);
    else {
      const otherTab = tab === 'tracks' ? '/explore?tab=artists' : '/explore';
      pageMemory.get(otherTab).scroll = 0;
      submitted.search = query;
    }
  }
</script>

<div class="page-content">
  <PageHeader title="Explore">
    <form
      class="flex items-stretch gap-2"
      onsubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <SearchField
        bind:value={view.search}
        compact
        onclear={() => { submitted.search = ''; resetPageScroll(page.url); }}
        label="Search online"
        placeholder="Search tracks or artists…"
        maxlength={500}
      />
      <button
        type="submit"
        class="button-primary min-h-12 min-w-12 px-0 sm:px-4"
        aria-label="Search"
        aria-busy={active.loading}
        disabled={active.loading || !view.search.trim()}
        >{#if active.loading}<LoaderCircle
            class="h-4 w-4 animate-spin"
            aria-hidden="true"
          />{:else}<Search class="h-4 w-4 sm:hidden" aria-hidden="true" />{/if}<span class="hidden sm:inline"
          >Search</span
        ></button
      >
    </form>
    <div role="tablist" aria-label="Explore results" class="flex flex-wrap gap-2">
      {#each tabs as item (item)}
        <button
          type="button"
          role="tab"
          id={`explore-tab-${item}`}
          aria-controls="explore-results"
          aria-selected={tab === item}
          tabindex={tab === item ? 0 : -1}
          onkeydown={tabKey}
          onclick={() => selectTab(item)}
          class="inline-flex min-h-11 items-center rounded-lg border px-4 text-sm font-medium transition-colors {tab ===
          item
            ? 'border-emerald-400/20 bg-emerald-400/15 text-emerald-300'
            : 'border-zinc-800 bg-zinc-900/50 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
          >{item === 'tracks' ? 'Tracks' : 'Artists'}</button
        >
      {/each}
    </div>
    <p role="status" class="sr-only">
      {active.loading ? 'Searching YouTube and YouTube Music…' : ''}
    </p>
  </PageHeader>
  <div id="explore-results" role="tabpanel" aria-labelledby={`explore-tab-${tab}`} tabindex="0">
    {#if !submitted.search}
      {#if history.length}
        <section class="mb-6">
          <h3 class="mb-2 text-xl font-semibold tracking-tight">Recent searches</h3>
          {#each history as item (item)}
            <div class="flex items-center border-b border-zinc-800/70 hover:bg-zinc-900/60">
              <button class="flex min-h-12 min-w-0 flex-1 items-center gap-3 text-left text-sm"
                onclick={() => { view.search = item; submit(); }}>
                <History class="size-4 shrink-0 text-zinc-400" />
                <span class="truncate">{item}</span>
              </button>
              <button class="icon-button" aria-label={'Remove search ' + item}
                onclick={() => saveHistory(history.filter(value => value !== item))}><X class="size-4" /></button>
            </div>
          {/each}
        </section>
      {/if}
      {#if channels.length}
        <h3 class="mb-2 text-xl font-semibold tracking-tight">Subscriptions</h3>
        <ArtistResults artists={channels.slice(0, 6)} {subscribed} />
      {:else if !history.length}
        <p class="py-4 text-sm text-zinc-400">Search YouTube and YouTube Music by title, artist, or video link.</p>
      {/if}
    {:else if active.query === submitted.search}
      {#if tab === 'tracks' && online.results.length}
        <TrackTable tracks={online.results} resetKey={online.resultVersion} />
      {:else if tab === 'artists' && artistSearch.results.length}
        <ArtistResults artists={artistSearch.results} {subscribed} />
      {:else if !active.loading && active.error}
        <EmptyState title="Search failed" description="Try loading the results again.">
          <button
            type="button"
            class="button-secondary"
            onclick={() => void active.search(submitted.search)}>Retry</button
          >
        </EmptyState>
      {:else if !active.loading}
        <EmptyState
          title={active.next
            ? 'No new results yet'
            : tab === 'artists'
              ? 'No artists found'
              : 'No tracks found'}
          description={active.next
            ? 'More search results are available.'
            : 'Try a different search.'}
        />
      {/if}
      {#if active.next !== null}
        <LoadMore
          loading={active.loadingMore}
          error={active.moreError}
          onclick={() => void active.loadMore()}
        />
      {/if}
    {/if}
  </div>
</div>
