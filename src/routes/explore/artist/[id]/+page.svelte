<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { untrack } from 'svelte';
  import { ArrowLeft, LoaderCircle, Search } from 'lucide-svelte';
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
  const catalogue = $derived(artistCatalogue(id, music ? 'youtubeMusic' : 'youtube', query));
  const tracks = $derived(catalogue.results.map((track) => library.snapshot(track)));
  let draft = $state('');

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
    if (target === `${page.url.pathname}${page.url.search}`) {
      if (catalogue.error) void catalogue.search();
    } else {
      void goto(target, { keepFocus: true });
    }
  }
</script>

<div class="page-content">
  <PageHeader title={catalogue.metadata || artist?.name || 'Artist'}>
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
    <TrackTable {tracks} resetKey={`${id}:${music}:${query}:${catalogue.resultVersion}`} />
  {:else if catalogue.error}
    <EmptyState
      title={query ? 'Could not search artist tracks' : 'Could not load the artist catalogue'}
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
      title={catalogue.next ? 'No matches yet' : query ? 'No matching tracks' : 'No tracks found'}
      description={catalogue.next
        ? 'More results are available.'
        : query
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
