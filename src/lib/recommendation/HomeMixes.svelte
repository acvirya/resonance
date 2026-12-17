<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { ChevronRight, Play } from 'lucide-svelte';
  import Modal from '$lib/components/Modal.svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import { eventHistory } from '$lib/events/history';
  import { queue } from '$lib/playback/queue.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { homeMixes, type HomeMix } from './home.svelte';

  let { key, mixes, timestamp }: { key: string | null; mixes: HomeMix[]; timestamp: number } = $props();
  const heading = $props.id();
  let chosen = $state.raw<{ id: string; key: string }>();
  let busy = $state(false);
  const current = $derived(chosen?.key === key ? mixes.find(({ id }) => id === chosen?.id) : undefined);

  $effect(() => {
    if (!isTauri()) return;
    if (key) homeMixes.load(key, connectivity.online, timestamp);
    if (chosen && chosen.key !== key) chosen = undefined;
  });

  function reason(mix: HomeMix): string {
    const anchors = mix.anchors.map((track) => preferences.displayTitle(library.snapshot(track)));
    return `Because you played ${anchors.join(' · ')}`;
  }

  async function openMix(mix: HomeMix) {
    if (!key) return;
    const request = { id: mix.id, key };
    chosen = request;
    try {
      const tracks = await homeMixes.validate(mix, connectivity.online);
      if (tracks?.length === 0 && key === request.key && chosen === request) {
        chosen = undefined;
        toasts.show('No tracks from this mix are currently available.', 'info');
      }
    } catch {
      // Keep the saved list open. The playback actions can try validation again.
    }
  }

  async function act(mix: HomeMix, position?: 'next' | 'last') {
    if (busy || !key) return;
    const requestKey = key;
    busy = true;
    try {
      const validated = await homeMixes.validate(mix, connectivity.online);
      if (!validated || requestKey !== key) return;
      const visible = new Set(current?.tracks.map((track) => track.youtubeId));
      const tracks = validated.filter((track) => visible.has(track.youtubeId));
      if (!tracks.length) {
        toasts.show('No tracks from this mix are currently available.', 'info');
        return;
      }
      if (position) queue.queueMany(tracks, position, 'mix');
      else queue.playAll(tracks, eventHistory.action('Play mix'));
      chosen = undefined;
    } catch (error) {
      toasts.show(error);
    } finally {
      busy = false;
    }
  }
</script>

{#if mixes.length}
  <section aria-labelledby={heading} class="space-y-2">
    <h3 id={heading} class="text-lg font-semibold">Made for You</h3>
    <ul class="grid grid-cols-[repeat(auto-fit,minmax(min(100%,16rem),1fr))] gap-2">
      {#each mixes as mix (mix.id)}
        {@const title = mix.theme ?? reason(mix)}
        <li class="min-w-0">
          <button type="button" onclick={() => openMix(mix)}
            class="flex w-full min-w-0 items-center gap-3 rounded-lg border border-zinc-800 bg-zinc-900/55 p-3 text-left hover:bg-zinc-800/70">
            <TrackCover track={mix.anchors[0] ?? mix.tracks[0]} thumbnailWithoutSource />
            <span class="min-w-0 flex-1">
              <span class="block truncate text-sm font-semibold">{title}</span>
              {#if mix.theme}<span class="block truncate text-xs text-zinc-400">{reason(mix)}</span>{/if}
              <span class="block text-xs text-zinc-400">{mix.tracks.length} {mix.tracks.length === 1 ? 'track' : 'tracks'}</span>
            </span>
            <ChevronRight class="size-4 shrink-0 text-zinc-400" />
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if current}
  <Modal title={current.theme ?? reason(current)} width="2xl" {busy} onclose={() => { chosen = undefined; }}>
    {#if current.theme}<p class="pb-3 text-sm text-zinc-400">{reason(current)}</p>{/if}
    <div class="flex flex-wrap gap-2 pb-3">
      <button type="button" class="button-primary" data-initial-focus disabled={busy} onclick={() => act(current!)}>
        <Play class="size-4" />Play Mix
      </button>
      <button type="button" class="button-secondary" disabled={busy} onclick={() => act(current!, 'next')}>Queue Next</button>
      <button type="button" class="button-secondary" disabled={busy} onclick={() => act(current!, 'last')}>Queue Last</button>
    </div>
    <ol aria-label="Mix tracks" class="divide-y divide-zinc-800">
      {#each current.tracks as track (track.id)}
        {@const display = library.snapshot(track)}
        <li class="flex min-w-0 items-center gap-3 py-2">
          <TrackCover track={display} thumbnailWithoutSource />
          <span class="min-w-0">
            <span class="block truncate text-sm font-medium">{preferences.displayTitle(display)}</span>
            <span class="block truncate text-xs text-zinc-400">{display.artist || 'Unknown Artist'}</span>
          </span>
        </li>
      {/each}
    </ol>
  </Modal>
{/if}
