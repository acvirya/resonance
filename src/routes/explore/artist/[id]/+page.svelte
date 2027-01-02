<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { setSubscription, subscriptionStatus } from '$lib/subscriptions/subscriptions';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { untrack } from 'svelte';
  import { ArrowLeft, Bell, BellRing, LoaderCircle, Search } from 'lucide-svelte';
  import ArtistAvatar from '$lib/subscriptions/ArtistAvatar.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import LoadMore from '$lib/components/LoadMore.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { artistCatalogue, artistSearch } from '$lib/stores/artist-search.svelte';
  import { library } from '$lib/stores/library.svelte';

  const id = $derived(page.params.id ?? '');
  const music = $derived(page.url.searchParams.get('source') === 'music');
  const query = $derived(page.url.searchParams.get('q')?.trim() ?? '');
  const artist = $derived(artistSearch.results.find((item) => item.id === id));
  const catalogue = $derived(artistCatalogue(id, music ? 'youtubeMusic' : 'youtube'));
  let draft = $state('');
  const filter = $derived(draft.trim().toLowerCase());
  const loaded = $derived(catalogue.results.map((track) => library.snapshot(track)));
  const tracks = $derived(filter ? loaded.filter((track) =>
    [track.title, track.artist, track.album, ...(track.metadata?.titles?.map((title) => title.name) ?? [])]
      .some((text) => text?.toLowerCase().includes(filter))
  ) : loaded);
  const name = $derived(catalogue.metadata || artist?.name || 'Artist');
  const subscribable = $derived(isTauri() && /^UC[a-zA-Z0-9_-]{22}$/.test(id));
  let subscribed = $state<boolean>();
  let savingSubscription = $state(false);
  let statusFailed = $state(false);
  let statusAttempt = $state(0);
  let subscriptionVisit = 0;

  $effect(() => {
    const channelId = id;
    statusAttempt;
    const visit = subscriptionVisit;
    statusFailed = false;
    subscribed = undefined;
    savingSubscription = false;
    if (subscribable) {
      void subscriptionStatus(channelId)
        .then((status) => { if (visit === subscriptionVisit) subscribed = status; })
        .catch((error) => {
          if (visit !== subscriptionVisit) return;
          statusFailed = true;
          toasts.show(error);
        });
    }
    return () => { subscriptionVisit++; };
  });

  async function toggleSubscription() {
    if (subscribed === undefined || savingSubscription) return;
    const channelId = id;
    const visit = subscriptionVisit;
    const enabled = !subscribed;
    savingSubscription = true;
    try {
      await setSubscription(channelId, name === 'Artist' ? channelId : name, enabled, artist?.avatarUrl);
      if (visit === subscriptionVisit) subscribed = enabled;
    } catch (error) {
      toasts.show(error);
    } finally {
      if (visit === subscriptionVisit) savingSubscription = false;
    }
  }

  $effect(() => {
    id;
    draft = query;
  });
  $effect(() => {
    const view = catalogue;
    untrack(() => {
      if (!view.resultVersion) void view.search();
    });
  });

  function submitSearch(keyword: string) {
    const params = new URLSearchParams();
    if (music) params.set('source', 'music');
    if (keyword.trim()) params.set('q', keyword.trim());
    const target = `/explore/artist/${id}${params.size ? `?${params}` : ''}`;
    if (target !== `${page.url.pathname}${page.url.search}`) {
      void goto(target, { keepFocus: true });
    }
  }
</script>

<div class="page-content">
  <PageHeader title={name}>
    {#snippet leading()}
      <a
        href="/explore?tab=artists"
        class="icon-button size-8 shrink-0"
        aria-label="Back to artists"
        title="Back to artists"
      >
        <ArrowLeft class="size-4" />
      </a>
      <ArtistAvatar subscriptionId={subscribed ? id : undefined} avatarUrl={artist?.avatarUrl} />
    {/snippet}
    {#snippet trailing()}
      {#if subscribable && statusFailed}
        <button class="button-secondary" onclick={() => statusAttempt++}>
          Retry subscription status
        </button>
      {:else if subscribable}
        <button type="button" class="button-secondary min-h-9 shrink-0 px-2.5 py-1 text-xs sm:px-3 sm:text-sm"
          disabled={(!subscribed && !artist?.name && !catalogue.metadata) || subscribed === undefined || savingSubscription}
          onclick={() => void toggleSubscription()}>
          {#if subscribed}<BellRing class="size-4" aria-hidden="true" />
          {:else}<Bell class="size-4" aria-hidden="true" />{/if}
          {subscribed ? 'Unsubscribe' : 'Subscribe'}
        </button>
      {/if}
    {/snippet}
    <form
      class="flex items-stretch gap-2"
      onsubmit={(event) => {
        event.preventDefault();
        submitSearch(draft);
      }}
    >
      <SearchField
        compact
        bind:value={draft}
        label="Search artist tracks"
        placeholder="Search tracks by this artist…"
        maxlength={500}
        onclear={() => {
          if (query) submitSearch('');
        }}
      />
      <button
        type="submit"
        class="button-primary min-h-12 min-w-12 px-0 sm:px-4"
        aria-label="Search"
        disabled={!draft.trim() && !query}
      >
        <Search class="size-4 sm:hidden" aria-hidden="true" />
        <span class="hidden sm:inline">Search</span>
      </button>
    </form>
  </PageHeader>
  {#if tracks.length}
    <TrackTable {tracks} resetKey={`${id}:${music}:${filter}:${catalogue.resultVersion}`} />
  {:else if catalogue.error}
    <EmptyState
      title={'Could not load the artist catalogue'}
      description={catalogue.error}
    >
      <button type="button" class="button-secondary" onclick={() => void catalogue.search()}
        >Retry</button
      >
    </EmptyState>
  {:else if catalogue.loading || !catalogue.resultVersion}
    <p role="status" class="flex items-center gap-2 text-sm text-zinc-400">
      <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
      {query ? 'Searching tracks…' : 'Loading tracks…'}
    </p>
  {:else}
    <EmptyState
      title={catalogue.next ? 'No matches yet' : filter ? 'No matching tracks' : 'No tracks found'}
      description={catalogue.next
        ? 'More results are available.'
        : filter
          ? 'Try a different search.'
          : 'This channel has no available videos.'}
    />
  {/if}
  {#if catalogue.next !== null}
    <LoadMore
      loading={catalogue.loadingMore}
      error={catalogue.moreError}
      onclick={() => void catalogue.loadMore()}
    />
  {/if}
</div>
