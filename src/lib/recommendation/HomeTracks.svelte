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
  let { title, items, footer, artwork = false, subscription = false }: {
    title: string;
    items: HomeTrack[];
    footer?: Snippet;
    artwork?: boolean;
    subscription?: boolean;
  } = $props();
  const id = $props.id();
</script>

{#if items.length || footer}
  <section aria-labelledby={id} class="@container space-y-3">
    <h3 id={id} class="text-xl font-semibold tracking-tight">{title}</h3>
    {#if items.length}
      <ul class="grid {subscription ? 'divide-y divide-zinc-800/70' : artwork
        ? 'grid-cols-2 gap-4 @min-[30rem]:grid-cols-3 @min-[48rem]:grid-cols-4 @min-[58rem]:grid-cols-6'
        : 'gap-x-4 gap-y-1 @min-[32rem]:grid-cols-2 @min-[50rem]:grid-cols-3'}">
        {#each items as { track, reason, date } (track.id)}
          {@const current = library.snapshot(track)}
          {@const title = preferences.displayTitle(current)}
          <li class="relative flex min-w-0 items-center {artwork ? 'items-start rounded-xl' : 'rounded-lg hover:bg-zinc-900'}">
            <button
              type="button" class="play-track flex min-w-0 flex-1 gap-3 text-left {artwork ? 'flex-col' : 'items-center py-2'}"
              aria-label={`Play ${title}`} onclick={() => void queue.playTrackSolo(current)}
              oncontextmenu={(event) => trackMenu(event, current)}
            >
              {#if artwork}
                <span class="aspect-square w-full overflow-hidden rounded-xl">
                  <TrackCover track={current} size="fill" thumbnailWithoutSource />
                </span>
              {:else}
                <span class="size-12 shrink-0">
                  <TrackCover track={current} size="fill" thumbnailWithoutSource />
                </span>
              {/if}
              <span class="min-w-0 flex-1 {artwork ? 'w-full pr-8' : ''}">
                <span class="flex min-w-0 items-start gap-1 text-sm font-semibold">
                  <span class="truncate">{title}</span><TrackAvailability track={current} />
                </span>
                <span class="mt-0.5 block truncate text-xs text-zinc-400">
                  {reason ?? (current.artist || 'Unknown Artist')}
                  {#if date}<span class="@min-[32rem]:hidden">{"\u2022"} {date}</span>{/if}
                </span>
              </span>
            </button>
            {#if subscription}
              <span class="hidden w-20 text-right text-xs text-zinc-400 @min-[32rem]:block">{date}</span>
              <span class="w-14 shrink-0 pr-2 text-right text-xs tabular-nums text-zinc-400">{formatTime(current.duration)}</span>
            {/if}
            {#if !subscription || !desktop}
              <button type="button" class="icon-button shrink-0 {artwork ? 'absolute right-0 bottom-0' : ''}" aria-label={`Actions for ${title}`}
                onclick={(event) => trackMenu(event, current)}><Ellipsis class="size-4" /></button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {@render footer?.()}
  </section>
{/if}

<style>
  li:has(> .play-track:focus-visible) {
    outline: 2px solid #34d399;
    outline-offset: -2px;
  }
  .play-track:focus-visible {
    outline: none;
  }
</style>
