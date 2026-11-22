<script lang="ts">
  import { beforeNavigate, goto } from '$app/navigation';
  import { page } from '$app/state';
  import { untrack } from 'svelte';
  import { online } from '$lib/stores/online.svelte';
  import { artistSearch } from '$lib/stores/artist-search.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import ArtworkImage from '$lib/components/ArtworkImage.svelte';
  import {
    ChevronLeft,
    ChevronRight,
    LoaderCircle,
    Pause,
    Play,
    Search,
    UserRound,
  } from 'lucide-svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import { isBilibiliLink } from '$lib/services/tracks';
  import { player } from '$lib/playback/player.svelte';
  import { queue } from '$lib/playback/queue.svelte';

  const tabs = ['tracks', 'artists'] as const;
  type Tab = (typeof tabs)[number];
  const view = pageMemory.get('/explore');
  const submitted = pageMemory.get('/explore:submitted');
  const artistView = pageMemory.get('/explore:artists');
  const bilibili = $derived(isBilibiliLink(submitted.search));
  const tab = $derived(
    !bilibili && page.url.searchParams.get('tab') === 'artists' ? 'artists' : 'tracks',
  );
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

  beforeNavigate(() => {
    if (tab === 'artists' && artistSearch.results.length) {
      artistView.scroll = document.querySelector('main')?.scrollTop ?? 0;
      pageMemory.save(artistView);
    }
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
    artistView.scroll = 0;
    if (query === submitted.search) void active.search(query);
    else submitted.search = query;
  }

  function restoreArtistScroll(list: HTMLElement) {
    const frame = requestAnimationFrame(() => {
      list.closest('main')?.scrollTo({ top: artistView.scroll });
    });
    return { destroy: () => cancelAnimationFrame(frame) };
  }

  function showTrackPage(offset: number, button: HTMLButtonElement) {
    const main = button.closest('main');
    main?.scrollTo({ top: 0 });
    void online.search(submitted.search, offset);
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
        label="Search online"
        placeholder="Search tracks, artists, or video links…"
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
          />{:else}<Search class="h-4 w-4" aria-hidden="true" />{/if}<span class="hidden sm:inline"
          >Search</span
        ></button
      >
    </form>
    {#if !bilibili}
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
            class="inline-flex min-h-11 items-center rounded-full border px-4 text-sm font-medium transition-colors {tab ===
            item
              ? 'border-emerald-400/30 bg-emerald-400/10 text-emerald-300'
              : 'border-zinc-800 bg-zinc-900/50 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
            >{item === 'tracks' ? 'Tracks' : 'Artists'}</button
          >
        {/each}
      </div>
    {/if}
    <p role="status" class="sr-only">
      {active.loading
        ? bilibili
          ? 'Loading Bilibili video…'
          : 'Searching YouTube and YouTube Music…'
        : ''}
    </p>
  </PageHeader>
  {#if bilibili}
    <section id="explore-results" aria-label="Bilibili preview">{@render results()}</section>
  {:else}
    <div id="explore-results" role="tabpanel" aria-labelledby={`explore-tab-${tab}`} tabindex="0">
      {@render results()}
    </div>
  {/if}
</div>

{#snippet results()}
  {#if !submitted.search}
    <EmptyState title="Explore music" description="Enter a track title or artist name." />
  {:else if active.query === submitted.search}
    {#if bilibili && online.results[0]?.source === 'bilibili'}
      {@const track = online.results[0]}
      {@const playing = queue.currentTrack?.id === track.id && player.isPlaying}
      <button
        type="button"
        class="flex w-full min-w-0 items-center gap-3 rounded-xl border border-zinc-800 bg-zinc-900/50 p-3 text-left hover:border-zinc-600 hover:bg-zinc-900"
        aria-label={`${playing ? 'Pause' : 'Play'} ${track.title}`}
        disabled={player.isLoading || queue.isNavigating}
        onclick={() => {
          if (player.isLoaded(track) && !player.isFinished) void player.togglePlay();
          else void queue.playPreview(track);
        }}
      >
        <TrackCover {track} />
        <span class="min-w-0 flex-1">
          <span class="block truncate text-sm font-medium">{track.title}</span>
          <span class="block truncate text-xs text-zinc-400"
            >{track.artist ? `${track.artist} · ` : ''}Bilibili</span
          >
        </span>
        {#if playing}<Pause class="size-5 shrink-0 text-emerald-400" aria-hidden="true" />
        {:else}<Play class="size-5 shrink-0 text-emerald-400" aria-hidden="true" />{/if}
      </button>
    {:else if tab === 'tracks' && online.results.length}
      <TrackTable tracks={online.results} resetKey={online.resultVersion} />
    {:else if tab === 'artists' && artistSearch.results.length}
      <ul use:restoreArtistScroll class="grid min-w-0 gap-2 md:grid-cols-2 xl:grid-cols-3">
        {#each artistSearch.results as artist (artist.id)}
          <li class="min-w-0">
            <a
              href={`/explore/artist/${artist.id}${artist.source === 'youtubeMusic' ? '?source=music' : ''}`}
              class="flex min-w-0 items-center gap-3 rounded-xl border border-zinc-800 bg-zinc-900/50 p-3 hover:border-zinc-600 hover:bg-zinc-900"
            >
              <span
                class="flex size-11 shrink-0 items-center justify-center overflow-hidden rounded-full bg-zinc-800 text-zinc-400"
              >
                <ArtworkImage sources={[artist.avatarUrl]} alt="">
                  <UserRound class="size-5" aria-hidden="true" />
                </ArtworkImage>
              </span>
              <span class="min-w-0 flex-1">
                <span class="block truncate text-sm font-medium" title={artist.name}
                  >{artist.name}</span
                >
                <span class="block text-xs text-zinc-400"
                  >{artist.source === 'youtubeMusic' ? 'YouTube Music' : 'YouTube'}</span
                >
              </span>
              <ChevronRight class="size-4 shrink-0 text-zinc-500" aria-hidden="true" />
            </a>
          </li>
        {/each}
      </ul>
    {:else if !active.loading && active.error}
      <EmptyState
        title={bilibili ? 'Could not load Bilibili video' : 'Search failed'}
        description={bilibili ? online.error : 'Try loading the results again.'}
      >
        <button
          type="button"
          class="button-secondary"
          onclick={() =>
            tab === 'tracks'
              ? void online.search(submitted.search, online.offset)
              : void artistSearch.search(submitted.search)}>Retry</button
        >
      </EmptyState>
    {:else if !active.loading}
      <EmptyState
        title={tab === 'artists'
          ? 'No artists found'
          : online.nextOffset != null || online.previousOffset != null
            ? 'No new tracks on this page'
            : 'No tracks found'}
        description={tab === 'tracks' && online.nextOffset != null
          ? 'More search results are available.'
          : 'Try a different search.'}
      />
    {/if}
    {#if tab === 'tracks' && (online.previousOffset != null || online.nextOffset != null)}
      <nav aria-label="Track search pages" class="mt-3 flex flex-wrap justify-end gap-2">
        {#if online.previousOffset != null}
          {@const offset = online.previousOffset}
          <button
            type="button"
            class="button-secondary"
            onclick={(event) => showTrackPage(offset, event.currentTarget)}
          >
            <ChevronLeft class="size-4" aria-hidden="true" /> Previous
          </button>
        {/if}
        {#if online.nextOffset != null}
          {@const offset = online.nextOffset}
          <button
            type="button"
            class="button-secondary"
            onclick={(event) => showTrackPage(offset, event.currentTarget)}
          >
            Next <ChevronRight class="size-4" aria-hidden="true" />
          </button>
        {/if}
      </nav>
    {/if}
  {/if}
{/snippet}
