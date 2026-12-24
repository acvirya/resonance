<script lang="ts">
  import { ChevronDown, ChevronUp, ListMusic, LoaderCircle, Trash2 } from 'lucide-svelte';
  import Drawer from '$lib/components/Drawer.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { library } from '$lib/stores/library.svelte';
  import type { Track } from '$lib/types/music';
  import { queue } from './queue.svelte';
  import { searchQueue } from './queue-search';
  import QueueTrackList from './QueueTrackList.svelte';

  let { docked = false }: { docked?: boolean } = $props();
  const radio = queue.radio;
  let search = $state('');
  const query = $derived(search.trim());
  let result = $state.raw<{ query: string; playing: Track[]; upNext: Track[] }>();
  let filtering = $state(false);
  let scroller: HTMLDivElement;
  let top = $state<HTMLDivElement>();
  let upNext = $state<HTMLDivElement>();
  let upNextStart: HTMLDivElement;
  let topHeight = $state(0);
  let upNextHeight = $state(0);
  // Share the divider when the two sticky headers meet.
  const upNextInset = $derived(Math.max(0, topHeight - 1));

  const matching = $derived(result?.query === query ? result : null);
  const playing = $derived(query ? matching?.playing ?? [] : queue.queue);
  const suggestions = $derived(query ? matching?.upNext ?? [] : radio.suggestions);
  $effect(() => {
    const tracks = queue.queue;
    const recommendations = radio.suggestions;
    const term = query;
    if (!term) {
      filtering = false;
      return;
    }
    library.revision;
    const metadata = (track: Track) => library.snapshot(track);
    const controller = new AbortController();
    filtering = true;
    const timer = setTimeout(async () => {
      const [main, upcoming] = await Promise.all([
        searchQueue(tracks, term, controller.signal, metadata),
        searchQueue(recommendations, term, controller.signal, metadata),
      ]);
      if (controller.signal.aborted) return;
      result = { query: term, playing: main.map(({ track }) => track), upNext: upcoming.map(({ track }) => track) };
      filtering = false;
    }, 100);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  });

  function jump(toUpNext: boolean) {
    const start = toUpNext
      ? scroller.scrollTop + upNextStart.getBoundingClientRect().top - scroller.getBoundingClientRect().top - upNextInset
      : 0;
    scroller.scrollTo({
      top: start,
      behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth',
    });
  }
</script>

{#snippet content()}
  <div
    bind:this={scroller}
    data-queue-scroll
    class="relative min-h-0 flex-1 overflow-y-auto overscroll-none [scrollbar-gutter:stable]"
    onscrollcapture={() => contextMenu.closeIfAnchorMoved()}
  >
    <div bind:this={top} bind:clientHeight={topHeight} class="sticky top-0 z-30 bg-zinc-950 px-3 pt-3">
      <SearchField bind:value={search} label="Search queue" placeholder="Search the queue…" drawerFocus />
      {#if query}
        <p role="status" class="px-1 pt-2 text-xs text-zinc-500">
          {#if filtering || result?.query !== query}Searching…
          {:else}{playing.length} of {queue.queue.length} tracks{#if radio.suggestions.length} · {suggestions.length} Up Next{/if}{/if}
        </p>
      {/if}
      <div class="flex min-h-12 items-center justify-between gap-2 border-b border-zinc-800/75">
        <h2 class="min-w-0">
          <button type="button" onclick={() => jump(false)} title="Jump to Playing Tracks"
            class="flex min-w-0 items-center gap-2 rounded-lg px-1.5 py-2 text-sm font-semibold hover:bg-zinc-900">
            <ListMusic class="size-4 shrink-0 text-emerald-400" aria-hidden="true" />
            <span>Playing Tracks</span>
            <span class="text-xs font-normal tabular-nums text-zinc-400">{query ? playing.length : queue.queue.length}</span>
            <ChevronUp class="size-3.5 shrink-0 text-zinc-500" aria-hidden="true" />
          </button>
        </h2>
        <button type="button" onclick={() => queue.clearQueue()} disabled={!queue.queue.length}
          title="Clear Queue" aria-label="Clear Queue" class="icon-button shrink-0 hover:text-rose-400">
          <Trash2 class="size-4" />
        </button>
      </div>
    </div>

    <div inert={filtering} aria-busy={filtering}>
      {#if playing.length}
        <QueueTrackList tracks={playing} playing filtered={Boolean(query)} stickyHeader={top} bottomInset={upNextHeight} />
      {:else if !filtering}
        <p class="px-4 pb-4 pt-2 text-xs text-zinc-400">{query ? 'No matching tracks.' : 'The queue is empty.'}</p>
      {/if}
    </div>

    <div bind:this={upNextStart} aria-hidden="true"></div>
    <div bind:this={upNext} bind:clientHeight={upNextHeight} style:top={`${upNextInset}px`}
      class="sticky bottom-0 z-20 flex min-h-12 flex-wrap items-center justify-between gap-x-2 gap-y-1 border-y border-zinc-800/75 bg-zinc-950 px-3 py-1">
      <h2 class="min-w-0">
        <button type="button" data-up-next-jump onclick={() => jump(true)} title="Jump to Up Next"
          class="flex min-w-0 items-center gap-1.5 rounded-lg px-1.5 py-2 text-sm font-semibold hover:bg-zinc-900">
          <span>Up Next</span>
          <span class="text-xs font-normal tabular-nums text-zinc-400">{suggestions.length}</span>
          <ChevronDown class="size-3.5 shrink-0 text-zinc-500" aria-hidden="true" />
        </button>
      </h2>
      <div class="flex gap-0.5 rounded-lg bg-zinc-900 p-0.5 text-xs" role="group" aria-label="Up Next source">
        <button
          type="button"
          class="rounded-md px-2 py-1.5 aria-pressed:bg-zinc-700 aria-pressed:text-white disabled:text-zinc-600"
          aria-pressed={radio.mode === 'offline'}
          disabled={!radio.offlineEnabled}
          title={radio.offlineEnabled ? 'Use on-device recommendations' : 'Enable Offline Recommendations in Settings'}
          onclick={() => queue.setRecommendationMode('offline')}
        >Offline</button>
        <button
          type="button"
          class="rounded-md px-2 py-1.5 aria-pressed:bg-zinc-700 aria-pressed:text-white"
          aria-pressed={radio.mode === 'radio'}
          onclick={() => queue.setRecommendationMode('radio')}
        >Radio</button>
      </div>
    </div>

    <div inert={filtering} aria-busy={filtering} class="pb-[max(4px,env(safe-area-inset-bottom))]">
      {#if suggestions.length}
        <QueueTrackList tracks={suggestions} filtered={Boolean(query)} stickyHeader={upNext} />
      {:else if !filtering}
        <div aria-live="polite" class="px-4 pb-4 pt-2 text-xs text-zinc-400">
          {#if !connectivity.online && radio.mode === 'radio'}
            YouTube Music radio is unavailable offline.
          {:else if radio.phase === 'loading'}
            <span class="flex items-center gap-2">
              <LoaderCircle class="size-3.5 animate-spin text-emerald-400" aria-hidden="true" />
              Loading recommendations…
            </span>
          {:else if radio.phase === 'error'}
            Recommendations are unavailable.
            <button type="button" onclick={() => radio.retry()} class="ml-1 underline hover:text-white">Retry</button>
          {:else if query}
            No matching recommendations.
          {:else if radio.phase === 'empty'}
            {#if radio.reason === 'seedUnavailable'}
              This track has no compatible audio characteristics yet.
            {:else if radio.reason === 'noOfflineAudio'}
              No similar tracks have saved audio.
            {:else}
              No more recommendations.
            {/if}
          {:else}
            Start playback to load recommendations.
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/snippet}

{#if docked}
  <aside data-queue-docked aria-label="Queue" class="flex min-h-0 w-[22rem] shrink-0 flex-col border-l border-zinc-800 bg-zinc-950">
    {@render content()}
  </aside>
{:else}
  <Drawer label="Playing tracks" onclose={() => { queue.isDrawerOpen = false; }} fallbackFocus="[data-player-opener]">
    {@render content()}
  </Drawer>
{/if}
