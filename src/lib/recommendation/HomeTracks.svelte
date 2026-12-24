<script lang="ts">
  import { Ellipsis } from 'lucide-svelte';
  import type { Snippet } from 'svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import { trackMenu } from '$lib/services/track-actions';
  import { library } from '$lib/stores/library.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import type { HomeTrack } from './home.svelte';

  import { getUiPlatform } from '$lib/platform';
  import { formatTime } from '$lib/format-duration';

  const desktop = getUiPlatform() === 'desktop';
  let { title, items, footer, subscription = false }: { subscription?: boolean; title: string; items: HomeTrack[]; footer?: Snippet } = $props();
  const id = $props.id();
</script>

{#if items.length || footer}
  <section aria-labelledby={id} class="space-y-2">
    <h3 id={id} class="text-lg font-semibold">{title}</h3>
    {#if items.length}
      <ul class="grid grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))] gap-2">
        {#each items as { track, reason } (track.id)}
          {@const current = library.snapshot(track)}
          {@const title = preferences.displayTitle(current)}
          <li class="flex min-w-0 items-center rounded-lg border border-zinc-800 bg-zinc-900/55 hover:bg-zinc-800/70">
            <button
              type="button" class="flex min-w-0 flex-1 items-center gap-3 p-2.5 text-left"
              aria-label={`Play ${title}`} onclick={() => void queue.playTrackSolo(current)}
              oncontextmenu={(event) => trackMenu(event, current)}
            >
              <TrackCover track={current} thumbnailWithoutSource />
              <span class="min-w-0">
                <span class="flex min-w-0 items-start gap-1 text-sm font-semibold">
                  <span class="truncate">{title}</span><TrackAvailability track={current} />
                </span>
                <span class="block truncate text-xs text-zinc-400">{reason ?? (current.artist || 'Unknown Artist')}</span>
              </span>
            </button>
            {#if subscription}
              <span class="shrink-0 pr-2 text-xs tabular-nums text-zinc-400">{formatTime(current.duration)}</span>
            {/if}
            {#if !subscription || !desktop}
            <button type="button" class="icon-button mr-1 shrink-0" aria-label={`Actions for ${title}`}
              onclick={(event) => trackMenu(event, current)}><Ellipsis class="size-4" /></button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {@render footer?.()}
  </section>
{/if}
