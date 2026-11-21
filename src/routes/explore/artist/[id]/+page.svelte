<script lang="ts">
  import { page } from '$app/state';
  import { invoke } from '@tauri-apps/api/core';
  import { ArrowLeft, ChevronLeft, ChevronRight, LoaderCircle } from 'lucide-svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { artistSearch, type ArtistTracks } from '$lib/stores/artist-search.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';

  const id = $derived(page.params.id ?? '');
  const rawOffset = $derived(page.url.searchParams.get('offset') ?? '0');
  const offset = $derived(/^\d{1,5}$/.test(rawOffset) ? Number(rawOffset) : 0);
  const music = $derived(page.url.searchParams.get('source') === 'music');
  const artist = $derived(artistSearch.results.find((item) => item.id === id));
  let result = $state.raw<ArtistTracks>();
  let title = $state<{ id: string; name: string }>();
  let error = $state('');
  let retry = $state(0);
  const tracks = $derived(result?.tracks.map((track) => library.snapshot(track)) ?? []);

  $effect(() => {
    retry;
    const channelId = id;
    const start = offset;
    result = undefined;
    error = '';
    let current = true;
    void invoke<ArtistTracks>('online_artist_tracks', {
      channelId,
      offset: start,
      source: music ? 'youtubeMusic' : 'youtube',
    })
      .then((data) => {
        if (!current) return;
        connectivity.succeeded();
        result = data;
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

  function pageLink(start: number) {
    const params = new URLSearchParams();
    if (result?.source === 'youtubeMusic') params.set('source', 'music');
    if (start) params.set('offset', String(start));
    return `/explore/artist/${id}${params.size ? `?${params}` : ''}`;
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
  </PageHeader>
  {#if tracks.length}
    <TrackTable {tracks} indexOffset={offset} resetKey={`${id}:${offset}`} />
  {:else if error}
    <EmptyState
      title="Could not load the artist catalogue"
      description="Try loading this channel's videos again."
    >
      <button type="button" class="button-secondary" onclick={() => retry++}>Retry</button>
    </EmptyState>
  {:else if result}
    <EmptyState title="No videos" description="There are no public videos on this page." />
  {:else}
    <p class="flex items-center gap-2 text-sm text-zinc-400" role="status">
      <LoaderCircle class="size-4 animate-spin" aria-hidden="true" /> Loading artist catalogue…
    </p>
  {/if}
  {#if result && (result.previousOffset != null || result.nextOffset != null)}
    <nav aria-label="Artist catalogue pages" class="flex flex-wrap items-center justify-end gap-2">
      {#if result.previousOffset != null}
        <a href={pageLink(result.previousOffset)} class="button-secondary">
          <ChevronLeft class="size-4" aria-hidden="true" /> Previous
        </a>
      {/if}
      {#if result.nextOffset != null}
        <a href={pageLink(result.nextOffset)} class="button-secondary">
          Next <ChevronRight class="size-4" aria-hidden="true" />
        </a>
      {/if}
    </nav>
  {/if}
</div>
