<script lang="ts">
  import { onDestroy, untrack, type Snippet } from 'svelte';
  import { page } from '$app/state';
  import TrackTable from './TrackTable.svelte';
  import PageHeader from './PageHeader.svelte';
  import SearchField from './SearchField.svelte';
  import EmptyState from './EmptyState.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import {
    CollectionStore,
    trackRowHeight,
    type CollectionScope,
  } from '$lib/stores/collection.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import { nextCollectionSort } from '$lib/services/catalogue-query';
  import { resetPageScroll } from '$lib/services/page-scroll';

  let { hub, scope = 'library', embedded = false, enableSorting = scope !== 'recent' }: { hub?: Snippet; scope?: CollectionScope; embedded?: boolean; enableSorting?: boolean } =
    $props();
  const collection = new CollectionStore();
  const view = pageMemory.get(untrack(() => hub ? '/library:search' : `collection:${scope}`));
  const searching = $derived(!hub || !!view.search.trim());
  const sortable = $derived(enableSorting && scope !== 'recent');
  const field = $derived(scope === 'favorites' ? preferences.value.favoriteSortField
    : scope === 'downloaded' ? preferences.value.downloadedSortField : preferences.value.sortField);
  const order = $derived(scope === 'favorites' ? preferences.value.favoriteSortOrder
    : scope === 'downloaded' ? preferences.value.downloadedSortOrder : preferences.value.sortOrder);
  let resultKey = $state('');
  const title = $derived(
    scope === 'recent' ? 'Recents' : scope === 'downloaded' ? 'Downloaded' : scope === 'library' ? 'Collections' : 'Favorites',
  );
  $effect(() => pageMemory.save(view));
  $effect(() => {
    if (!searching) {
      resultKey = '';
      return;
    }
    const ready = library.ready;
    library.revision;
    const search = view.search;
    const value = preferences.value;
    const sort = sortable ? field : 'title';
    const sortOrder = sortable ? order : 'asc';
    const localized = { titleLanguage: value.titleLanguage, titleFallbackLanguage: value.titleFallbackLanguage };
    const sortKey = JSON.stringify([sort, sortOrder, sort === 'title' ? localized : null]);
    const key = JSON.stringify([scope, search, sortKey]);
    const url = page.url;
    const currentScope = scope;
    const timer = setTimeout(() => {
      if (!ready) return;
      const changed = key !== resultKey;
      if (changed && (resultKey || (view.sortKey && view.sortKey !== sortKey)))
        resetPageScroll(url);
      const saved = pageMemory.get(url.pathname + url.search).scroll;
      resultKey = key;
      view.sortKey = sortKey;
      collection.configure(
        {
          scope: hub ? 'all' : currentScope === 'downloaded' ? 'library' : currentScope,
          search,
          sort,
          descending: sortOrder === 'desc',
          ...(sort === 'title' ? localized : {}),
          offlineOnly: currentScope === 'downloaded',
        },
        changed ? Math.floor(saved / trackRowHeight) : undefined,
      );
    }, 150);
    return () => clearTimeout(timer);
  });
  onDestroy(() => collection.stop());
</script>

{#snippet search()}
  <SearchField
    bind:value={view.search}
    label={hub ? 'Search library' : scope === 'downloaded'
      ? 'Search downloaded tracks'
      : scope === 'recent' ? 'Search recents'
      : scope === 'favorites'
        ? 'Search favorites'
        : 'Search tracks'}
    placeholder={hub ? 'Search tracks and playlists…' : 'Search by title, artist, or album…'}
  />
{/snippet}

<div class={embedded ? 'min-w-0 space-y-4' : 'page-content'}>
  {#if !embedded}<PageHeader back={hub ? undefined : "Library"} title={hub ? "Library" : title}>{@render search()}</PageHeader>{/if}
  {#if searching}
  {#if hub}<h3 class="mb-2 text-lg font-semibold">Tracks</h3>{/if}
  <TrackTable source={collection} resetKey={resultKey} controls={embedded ? search : undefined}
    sorting={sortable ? {
      field, order,
      dateLabel: scope === 'favorites' ? 'Date favorited' : scope === 'downloaded' ? 'Date downloaded' : 'Date added',
      change: (column) => {
        const next = nextCollectionSort(field, order, column);
        preferences.update(scope === 'favorites'
          ? { favoriteSortField: next.sortField, favoriteSortOrder: next.sortOrder }
          : scope === 'downloaded'
            ? { downloadedSortField: next.sortField, downloadedSortOrder: next.sortOrder }
            : next);
      },
    } : undefined}
  />
  {#if !collection.error && (!library.ready || collection.total === null)}
    <p role="status" class="text-sm text-zinc-400">
      {library.ready ? 'Loading collections…' : 'Preparing collections…'}
    </p>
  {:else if hub && collection.total === 0}
    <p class="py-3 text-sm text-zinc-400">No matching tracks</p>
  {:else if collection.total === 0}
    <EmptyState
      title={view.search
        ? 'No matching tracks'
        : scope === 'downloaded'
          ? 'No tracks available offline'
          : scope === 'recent' ? 'No playback history yet'
          : scope === 'favorites'
            ? 'No favorites yet'
            : 'Your collection is empty'}
      description={scope === 'downloaded'
        ? 'Download tracks from their ⋯ menus to listen offline. Clearing download history keeps your saved audio.'
        : scope === 'recent' ? 'Play a track from Collections or Explore to start your listening history.'
        : scope === 'favorites'
          ? 'Tap the heart on a track to add it to Favorites.'
          : 'Find music in Explore and choose Add to collections. Download tracks to listen offline.'}
    >
      <a class="button-secondary" href="/explore">Find music</a>
    </EmptyState>
  {/if}
  {/if}
  {@render hub?.()}
</div>
