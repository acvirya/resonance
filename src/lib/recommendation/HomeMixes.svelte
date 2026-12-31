<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { ArrowUpRight, ChevronLeft, ChevronRight, Play } from 'lucide-svelte';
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
  let rail = $state<HTMLUListElement>();
  let canScrollBack = $state(false);
  let canScrollForward = $state(false);
  let drag: { id: number; x: number; y: number; captured: boolean } | undefined;

  // Capture horizontal drags on the rail so release cannot activate a card.
  // Vertical gestures still scroll the page and trackpads use native scrolling.
  function startDrag(event: PointerEvent) {
    if (!event.isPrimary || event.button !== 0 || (!canScrollBack && !canScrollForward)) return;
    drag = { id: event.pointerId, x: event.clientX, y: event.clientY, captured: false };
  }

  function moveDrag(event: PointerEvent) {
    if (!rail || !drag || drag.id !== event.pointerId || drag.captured || !(event.buttons & 1)) return;
    const dx = Math.abs(event.clientX - drag.x);
    if (dx < 8 || dx <= Math.abs(event.clientY - drag.y)) return;
    rail.setPointerCapture(event.pointerId);
    drag.captured = true;
  }

  function endDrag(event: PointerEvent) {
    if (!drag || drag.id !== event.pointerId) return;
    const distance = drag.x - event.clientX;
    if (drag.captured && Math.abs(distance) >= 32) slide(Math.sign(distance));
    drag = undefined;
  }

  function measureRail(node: HTMLUListElement) {
    const update = () => {
      canScrollBack = node.scrollLeft > 1;
      canScrollForward = node.scrollLeft + node.clientWidth < node.scrollWidth - 1;
    };
    const resize = new ResizeObserver(update);
    const changes = new MutationObserver(update);
    changes.observe(node, { childList: true });
    resize.observe(node);
    node.addEventListener('scroll', update);
    return { destroy() {
      resize.disconnect();
      changes.disconnect();
      node.removeEventListener('scroll', update);
    } };
  }

  function slide(direction: number) {
    if (!rail || rail.children.length < 2) return;
    const distance = rail.children[1].getBoundingClientRect().left - rail.children[0].getBoundingClientRect().left;
    const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const index = Math.round(rail.scrollLeft / distance);
    rail.scrollTo({ left: (index + direction) * distance, behavior: reducedMotion ? 'instant' : 'smooth' });
  }

  let playing = $state.raw<typeof chosen>();
  const busy = $derived(!!chosen && playing === chosen);
  const current = $derived(chosen?.key === key ? mixes.find(({ id }) => id === chosen?.id) : undefined);

  $effect(() => {
    if (!isTauri()) return;
    if (key) homeMixes.load(key, connectivity.online, timestamp);
  });

  $effect(() => {
    if (chosen && !current) chosen = undefined;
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

  async function act(mix: HomeMix) {
    if (busy || !chosen) return;
    const request = chosen;
    playing = request;
    try {
      const validated = await homeMixes.validate(mix, connectivity.online);
      if (!validated || chosen !== request || request.key !== key) return;
      const visible = new Set(current?.tracks.map((track) => track.youtubeId));
      const tracks = validated.filter((track) => visible.has(track.youtubeId));
      if (!tracks.length) {
        toasts.show('No tracks from this mix are currently available.', 'info');
        return;
      }
      queue.playAll(tracks, eventHistory.action('Play mix'));
      chosen = undefined;
    } catch (error) {
      if (chosen === request) toasts.show(error);
    } finally {
      if (playing === request) playing = undefined;
    }
  }
</script>

{#if mixes.length}
  <section aria-labelledby={heading} class="@container">
    <div class="mb-3 flex min-h-9 items-center justify-between">
      <h3 id={heading} class="text-xl font-semibold tracking-tight">Made for You</h3>
      {#if canScrollBack || canScrollForward}
        <div class="flex gap-1">
          <button class="icon-button" aria-label="Previous mix" disabled={!canScrollBack} onclick={() => slide(-1)}>
            <ChevronLeft class="size-5" />
          </button>
          <button class="icon-button" aria-label="Next mix" disabled={!canScrollForward} onclick={() => slide(1)}>
            <ChevronRight class="size-5" />
          </button>
        </div>
      {/if}
    </div>
    <ul class="mix-rail" bind:this={rail} use:measureRail
      onpointerdown={startDrag} onpointermove={moveDrag} onpointerup={endDrag}
      onpointercancel={() => { drag = undefined; }}
    >
      {#each mixes as mix, index (mix.id)}
        {@const covers = [...mix.anchors, ...mix.tracks].slice(0, 3)}
        <li class="min-w-0 snap-start">
          <button type="button" class="mix-card" data-tone={index % 3}
            onpointerup={(event) => {
              // Chromium can omit the click immediately after a swipe. A drag
              // releases on the rail, so only a tap reaches the card.
              if (event.pointerType === 'touch' && event.isPrimary) void openMix(mix);
            }}
            onclick={() => { if (!chosen) void openMix(mix); }}
          >
            <span class="artwork" aria-hidden="true">
              {#each covers as track, position}
                <span class="sleeve" data-position={position}>
                  <TrackCover track={library.snapshot(track)} size="fill" thumbnailWithoutSource />
                </span>
              {/each}
            </span>
            <span class="flex min-w-0 flex-col items-start gap-2">
              <span class="line-clamp-2 text-2xl leading-tight font-bold tracking-tight @min-[58rem]:text-3xl">
                {mix.theme ?? reason(mix)}
              </span>
              {#if mix.theme}<span class="line-clamp-2 text-sm text-white/80">{reason(mix)}</span>{/if}
              <span class="mt-2 flex items-center gap-2 text-sm font-medium">
                {mix.tracks.length} {mix.tracks.length === 1 ? 'track' : 'tracks'}
                <ArrowUpRight class="size-4" aria-hidden="true" />
              </span>
            </span>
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

<style>
  .mix-rail {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 100%;
    gap: 1rem;
    overflow-x: auto;
    scroll-snap-type: x mandatory;
    scrollbar-width: none;
    overscroll-behavior-x: contain;
    user-select: none;
    touch-action: pan-y pinch-zoom;
  }
  @container (min-width: 42rem) {
    .mix-rail:has(li:nth-child(2)) { grid-auto-columns: calc(50% - 0.5rem); }
  }
  @container (min-width: 74rem) {
    .mix-rail:has(li:nth-child(3)) { grid-auto-columns: calc((100% - 2rem) / 3); }
  }
  .mix-card {
    position: relative;
    isolation: isolate;
    display: flex;
    align-items: center;
    width: 100%;
    height: 100%;
    min-height: 12rem;
    padding: 1.25rem 42% 1.25rem 1.25rem;
    overflow: hidden;
    text-align: left;
    border-radius: 1rem;
    background: linear-gradient(115deg, #211d3b 12%, #493574 64%, #8869b1);
  }
  .mix-card[data-tone="1"] { background: linear-gradient(115deg, #0b292b 12%, #19554e 64%, #4ba497); }
  .mix-card[data-tone="2"] { background: linear-gradient(115deg, #391e2a 12%, #843e42 64%, #d88462); }
  .mix-card:focus-visible { outline-offset: -3px; }
  .artwork {
    pointer-events: none;
    position: absolute;
    right: 5%;
    width: min(34%, 10.5rem);
    aspect-ratio: 1;
    transition: transform 180ms ease;
  }
  .mix-card:hover .artwork { transform: translateY(-3px); }
  .sleeve {
    position: absolute;
    inset: 10%;
    border-radius: 0.6rem;
    box-shadow: 0 6px 20px #0006;
    transform: rotate(7deg);
  }
  .sleeve[data-position="1"] { transform: translate(-17%, -16%) rotate(-12deg); z-index: -1; }
  .sleeve[data-position="2"] { transform: translate(22%, 16%) rotate(18deg); z-index: -2; }
  @media (prefers-reduced-motion: reduce) {
    .artwork { transition: none; }
  }
</style>
