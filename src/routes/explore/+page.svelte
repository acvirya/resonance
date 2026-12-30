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
  import { isTauri } from '@tauri-apps/api/core';
  import { subscribedChannels } from '$lib/subscriptions/subscriptions';
  import type { OnlineArtist } from '$lib/stores/artist-search.svelte';
  import { History, LoaderCircle, Search, X } from 'lucide-svelte';
  import LoadMore from '$lib/components/LoadMore.svelte';
  import TabChips from '$lib/components/TabChips.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import { resetPageScroll } from '$lib/services/page-scroll';

  const historyKey = 'resonance.explore.history';
  const queryLimit = 500;
  function recentSearches(items: unknown): string[] {
    if (!Array.isArray(items)) return [];
    const unique = new Map<string, string>();
    for (const item of items) {
      if (typeof item !== 'string') continue;
      const query = item.trim();
      if (!query || query.length > queryLimit) continue;
      const key = query.toLowerCase();
      if (!unique.has(key)) unique.set(key, query);
      if (unique.size === 8) break;
    }
    return [...unique.values()];
  }
  let history = $state<string[]>([]);
  let channels = $state<OnlineArtist[]>([]);
  const subscribed = $derived(new Set(channels.map(channel => channel.id)));
  let subscriptionsFailed = $state(false);

  async function loadSubscriptions() {
    subscriptionsFailed = false;
    try {
      const items = await subscribedChannels();
      channels = items.map(({ channelId: id, name }) => ({
        id, name, avatarUrl: artistSearch.results.find(item => item.id === id)?.avatarUrl ?? null, source: 'youtube',
      }));
    } catch {
      subscriptionsFailed = true;
    }
  }
  onMount(() => {
    try {
      const data = JSON.parse(localStorage.getItem(historyKey) ?? '[]');
      history = recentSearches(data);
    } catch { /* Storage may be unavailable. */ }
    if (isTauri()) void loadSubscriptions();
  });

  function saveHistory(items: string[]) {
    history = recentSearches(items);
    try { localStorage.setItem(historyKey, JSON.stringify(history)); }
    catch { /* Keep the current session usable. */ }
  }

  const tabs = [
    { id: 'tracks', label: 'Tracks' },
    { id: 'artists', label: 'Artists' },
  ] as const;
  type Tab = (typeof tabs)[number]['id'];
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

  function clearSearch() {
    submitted.search = '';
    void online.search('');
    void artistSearch.search('');
    resetPageScroll(page.url);
  }

  function submit() {
    const query = view.search.trim();
    if (!query) return;
    saveHistory([query, ...history]);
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
        onclear={clearSearch}
        label="Search online"
        placeholder="Search tracks or artists…"
        maxlength={queryLimit}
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
    <TabChips
      label="Explore results"
      prefix="explore"
      panel="explore-results"
      {tabs}
      selected={tab}
      onselect={selectTab}
    />
    <p role="status" class="sr-only">
      {active.loading ? 'Searching YouTube and YouTube Music…' : ''}
    </p>
  </PageHeader>
  <div id="explore-results" role="tabpanel" aria-labelledby={`explore-tab-${tab}`} tabindex="0">
    {#if subscriptionsFailed && (!submitted.search || tab === 'artists')}
      <div class="mb-3 flex flex-wrap items-center gap-3 text-sm" role="status">
        Could not load subscriptions.
        <button class="button-secondary" onclick={loadSubscriptions}>Retry subscriptions</button>
      </div>
    {/if}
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
