<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { invoke } from '@tauri-apps/api/core';
  import { ArrowLeft, ChevronLeft, ChevronRight, LoaderCircle, Search } from 'lucide-svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import {
    artistSearch,
    artistSearchModes,
    type ArtistTracks,
  } from '$lib/stores/artist-search.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';

  const id = $derived(page.params.id ?? '');
  const rawOffset = $derived(page.url.searchParams.get('offset') ?? '0');
  const offset = $derived(
    /^\d+$/.test(rawOffset) && Number.isSafeInteger(Number(rawOffset)) ? Number(rawOffset) : 0,
  );
  const music = $derived(page.url.searchParams.get('source') === 'music');
  const query = $derived(page.url.searchParams.get('q')?.trim() ?? '');
  const searchMode = $derived(
    artistSearchModes.find((mode) => mode === page.url.searchParams.get('mode')),
  );
  const artist = $derived(artistSearch.results.find((item) => item.id === id));
  let draft = $state('');
  let result = $state.raw<ArtistTracks>();
  let title = $state<{ id: string; name: string }>();
  let error = $state('');
  let retry = $state(0);
  let searchIdentity = '';
  const firstSeenOffsets = new Map<string, number>();
  const tracks = $derived(result?.tracks.map((track) => library.snapshot(track)) ?? []);

  $effect(() => {
    id;
    draft = query;
  });

  $effect(() => {
    retry;
    const channelId = id;
    const start = offset;
    const keyword = query;
    const identity = JSON.stringify([channelId, music, keyword]);
    if (identity !== searchIdentity) {
      searchIdentity = identity;
      firstSeenOffsets.clear();
    }
    result = undefined;
    error = '';
    let current = true;
    void invoke<ArtistTracks>('online_artist_tracks', {
      channelId,
      offset: start,
      source: music ? 'youtubeMusic' : 'youtube',
      ...(keyword ? { query: keyword } : {}),
      ...(keyword && searchMode ? { searchMode } : {}),
    })
      .then((data) => {
        if (!current) return;
        connectivity.succeeded();
        const matches = keyword
          ? data.tracks.filter((track) => {
              const previous = firstSeenOffsets.get(track.id);
              if (previous !== undefined && previous < start) return false;
              firstSeenOffsets.set(track.id, start);
              return true;
            })
          : data.tracks;
        result = { ...data, tracks: matches };
        if (data.name) title = { id: channelId, name: data.name };
      })
      .catch((failure) => {
        if (!current) return;
        connectivity.failed(failure);
        error = String(failure);
        toasts.show(error);
      });
    return () => {
      current = false;
    };
  });

  function artistLink(
    start: number,
    keyword: string,
    fromMusic: boolean,
    mode?: ArtistTracks['searchMode'],
  ) {
    const params = new URLSearchParams();
    if (fromMusic) params.set('source', 'music');
    if (keyword) params.set('q', keyword);
    if (mode) params.set('mode', mode);
    if (start) params.set('offset', String(start));
    return `/explore/artist/${id}${params.size ? `?${params}` : ''}`;
  }

  function pageLink(start: number) {
    return query
      ? artistLink(start, query, music, result?.searchMode)
      : artistLink(start, '', result?.source === 'youtubeMusic');
  }

  function submitSearch(keyword: string) {
    const target = artistLink(0, keyword.trim(), music);
    if (target === `${page.url.pathname}${page.url.search}`) {
      if (error) retry++;
    } else {
      void goto(target, { keepFocus: true });
    }
  }
</script>

<div class="page-content">
  <PageHeader title={(title?.id === id && title?.name) || artist?.name || 'Artist'}>
    {#snippet leading()}
      <a
        href="/explore?tab=artists"
        class="icon-button size-8 shrink-0"
        aria-label="Back to artists"
        title="Back to artists"
      >
        <ArrowLeft class="size-4" />
      </a>
    {/snippet}
    <form
      class="flex items-stretch gap-2"
      onsubmit={(event) => {
        event.preventDefault();
        submitSearch(draft);
      }}
    >
      <SearchField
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
        <Search class="size-4" aria-hidden="true" />
        <span class="hidden sm:inline">Search</span>
      </button>
    </form>
  </PageHeader>
  {#if tracks.length}
    <TrackTable
      {tracks}
      indexOffset={offset}
      resetKey={`${id}:${query}:${searchMode ?? ''}:${offset}`}
    />
  {:else if error}
    <EmptyState
      title={query ? 'Could not search artist tracks' : 'Could not load the artist catalogue'}
      description={query
        ? 'Try searching this artist again.'
        : "Try loading this channel's videos again."}
    >
      <button type="button" class="button-secondary" onclick={() => retry++}>Retry</button>
    </EmptyState>
  {:else if result}
    {#if query}
      <EmptyState
        title={result.nextOffset != null || result.previousOffset != null
          ? 'No matches on this page'
          : 'No matching tracks'}
        description={result.nextOffset != null
          ? 'The artist catalogue has more tracks to search.'
          : 'Try a different search.'}
      />
    {:else}
      <EmptyState title="No videos" description="There are no public videos on this page." />
    {/if}
  {:else}
    <p class="flex items-center gap-2 text-sm text-zinc-400" role="status">
      <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
      {query ? 'Searching artist tracks…' : 'Loading artist catalogue…'}
    </p>
  {/if}
  {#if result && (result.previousOffset != null || result.nextOffset != null)}
    <nav
      aria-label={query ? 'Artist search pages' : 'Artist catalogue pages'}
      class="flex flex-wrap items-center justify-end gap-2"
    >
      {#if result.previousOffset != null}
        <a href={pageLink(result.previousOffset)} class="button-secondary">
          <ChevronLeft class="size-4" aria-hidden="true" /> Previous
        </a>
      {/if}
      {#if result.nextOffset != null}
        <a href={pageLink(result.nextOffset)} class="button-secondary">
          {query && !tracks.length ? 'Continue searching' : 'Next'}
          <ChevronRight class="size-4" aria-hidden="true" />
        </a>
      {/if}
    </nav>
  {/if}
</div>
