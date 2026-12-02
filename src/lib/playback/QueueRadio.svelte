<script lang="ts">
  import { LoaderCircle, Play, Radio } from 'lucide-svelte';
  import { tick } from 'svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { queue } from './queue.svelte';
  import type { Track } from '$lib/types/music';

  const headingId = $props.id();
  const radio = queue.radio;
  let section: HTMLElement | undefined;

  async function play(track: Track, button: HTMLButtonElement): Promise<void> {
    const wasFocused = document.activeElement === button;
    const playback = queue.playRadioTrack(track);
    await tick();
    if (wasFocused && !button.isConnected && document.activeElement === document.body) {
      const next =
        section?.querySelector<HTMLElement>('button') ??
        section?.closest('[role="dialog"]')?.querySelector<HTMLElement>('[data-drawer-focus]');
      next?.focus({ preventScroll: true });
    }
    await playback;
  }
</script>

<section
  bind:this={section}
  aria-labelledby={headingId}
  class="flex max-h-[42%] min-h-0 shrink-0 flex-col border-t border-zinc-800/70"
>
  <div class="flex shrink-0 flex-wrap items-center gap-2 px-4 pt-3 pb-2">
    <Radio class="size-4.5 text-emerald-400" aria-hidden="true" />
    <h3 id={headingId} class="text-sm font-semibold text-white">Up Next</h3>
    {#if radio.suggestions.length}
      <span class="rounded-full bg-zinc-800 px-2 py-0.5 text-xs text-zinc-400">
        {radio.suggestions.length}
      </span>
    {/if}
    <div class="ml-auto flex gap-0.5 rounded-lg bg-zinc-900 p-0.5 text-xs" aria-label="Up Next source">
      <button
        type="button"
        class="rounded-md px-2 py-1.5 aria-pressed:bg-zinc-700 aria-pressed:text-white disabled:text-zinc-600"
        aria-pressed={radio.mode === 'offline'}
        disabled={!radio.offlineEnabled}
        title={radio.offlineEnabled ? 'Use on-device recommendations' : 'Enable Offline Recommendations in Settings'}
        onclick={() => radio.setMode('offline', queue.currentTrack)}
      >Offline</button>
      <button
        type="button"
        class="rounded-md px-2 py-1.5 aria-pressed:bg-zinc-700 aria-pressed:text-white"
        aria-pressed={radio.mode === 'radio'}
        onclick={() => radio.setMode('radio', queue.currentTrack)}
      >Radio</button>
    </div>
  </div>
  {#if radio.suggestions.length}
    <ul
      aria-labelledby={headingId}
      class="min-h-0 overflow-y-auto overscroll-contain px-3 pb-[max(12px,env(safe-area-inset-bottom))]"
    >
      {#each radio.suggestions as track (track.youtubeId)}
        <li>
          <button
            type="button"
            aria-label={`Play ${preferences.displayTitle(track)} from Up Next`}
            onclick={(event) => void play(track, event.currentTarget)}
            class="group flex min-h-13 w-full items-center gap-3 rounded-xl px-2.5 text-left hover:bg-zinc-900 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-emerald-400"
          >
            <TrackCover {track} size="sm" />
            <span class="min-w-0 flex-1">
              <span class="flex min-w-0 items-start gap-1 text-xs font-semibold text-zinc-200">
                <span class="min-w-0 truncate">{preferences.displayTitle(track)}</span>
                <TrackAvailability {track} />
              </span>
              <span class="block truncate text-[11px] text-zinc-400">
                {track.artist?.trim() || 'Unknown Artist'}
              </span>
            </span>
            <Play
              class="size-4 shrink-0 text-zinc-500 group-hover:text-emerald-400"
              aria-hidden="true"
            />
          </button>
        </li>
      {/each}
    </ul>
  {:else}
    <div aria-live="polite" class="min-h-0 overflow-y-auto px-5 pb-4 text-xs text-zinc-400">
      {#if !connectivity.online && radio.mode === 'radio'}
        YouTube Music radio is unavailable offline.
      {:else if radio.phase === 'loading'}
        <span class="flex items-center gap-2">
          <LoaderCircle class="size-3.5 animate-spin text-emerald-400" aria-hidden="true" />
          Loading recommendations…
        </span>
      {:else if radio.phase === 'error'}
        <span>Recommendations are unavailable.</span>
        <button type="button" onclick={() => radio.retry()} class="ml-1 underline hover:text-white">
          Retry
        </button>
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
</section>
