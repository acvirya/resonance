<script lang="ts">
  import { preferences } from '$lib/stores/preferences.svelte';
  import {
    Play,
    Pause,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat,
    Repeat1,
    Heart,
    Volume2,
    VolumeX,
    ListMusic,
    Music2,
    LoaderCircle,
    ChevronDown,
    MoreHorizontal,
  } from 'lucide-svelte';
  import { covers } from '$lib/services/covers';
  import { player } from './player.svelte';
  import { queue } from './queue.svelte';
  import type { Track } from '$lib/types/music';
  import { library } from '$lib/stores/library.svelte';
  import { desktop } from '$lib/stores/desktop.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import ArtworkImage from '$lib/components/ArtworkImage.svelte';
  import { tick } from 'svelte';
  import { fly } from 'svelte/transition';
  import { overlayMotion } from '$lib/components/overlay-motion';
  import { verticalSwipe } from '$lib/services/vertical-swipe';
  import { trackMenu } from '$lib/services/track-actions';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { getUiPlatform } from '$lib/platform';

  let {
    expanded = false,
    queueDocked = false,
    onopen = () => {},
    onclose = () => {},
  }: {
    expanded?: boolean;
    queueDocked?: boolean;
    onopen?: () => void;
    onclose?: () => void | Promise<void>;
  } = $props();
  let width = $state(1280);
  const mobile = getUiPlatform() === 'mobile';
  const compact = $derived((mobile || width < 768) && !desktop.mini);
  let panel: HTMLElement;

  $effect(() => {
    if (expanded && (!compact || !queue.currentTrack)) void onclose();
  });
  $effect(() => {
    if (!expanded) return;
    const previous = document.activeElement;
    let active = true;
    void tick().then(() => {
      if (active)
        panel
          .querySelector<HTMLButtonElement>('[aria-label="Close full player"]')
          ?.focus({ preventScroll: true });
    });
    return () => {
      active = false;
      cancelScrub();
      void tick().then(() => {
        if (expanded || queue.isDrawerOpen) return;
        const opener = panel?.querySelector<HTMLButtonElement>('[data-player-opener]');
        if (opener) opener.focus();
        else if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
      });
    };
  });

  function panelKeydown(event: KeyboardEvent) {
    if (!expanded || contextMenu.isOpen) return;
    if (event.key === 'Escape') {
      event.stopPropagation();
      void onclose();
    }
    if (event.key !== 'Tab') return;
    const controls = [
      ...panel.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled)'),
    ].filter((element) => element.getClientRects().length);
    const first = controls[0],
      last = controls.at(-1);
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  }

  let isFavorite = $derived(
    queue.currentTrack !== null && library.isFavorite(queue.currentTrack),
  );

  let isScrubbing = $state(false);
  let scrubTime = $state(0);
  let scrubTrack: Track | null = null;
  const displayTrack = $derived(queue.currentTrack ? library.snapshot(queue.currentTrack) : null);
  const coverSourceId = $derived(displayTrack?.filePath ? displayTrack.youtubeId : undefined);
  const coverPath = $derived(displayTrack?.filePath);
  let displayTime = $derived(!displayTrack ? 0 : isScrubbing ? scrubTime : player.currentTime);
  let duration = $derived.by(() => {
    const seconds = (player.isLoaded(queue.currentTrack) && player.duration) || displayTrack?.duration;
    return typeof seconds === 'number' && Number.isFinite(seconds) && seconds > 0 ? seconds : 0;
  });
  let seekMax = $derived(duration || 1);
  let seekTime = $derived(Math.min(seekMax, Math.max(0, displayTime)));
  let seekProgress = $derived((seekTime / seekMax) * 100);
  let previousVolume = $state(80);
  let localCoverUrl = $state<string | null>(null);

  let canPlay = $derived(queue.canPlay);
  const playing = $derived(!!displayTrack && player.isPlaying);
  const preparing = $derived(player.isLoading || !!queue.loadingTrack ||
    (queue.isNavigating && player.isFinished && !player.error));
  const playLabel = $derived(preparing ? 'Preparing audio' : player.isBuffering ? 'Buffering audio' :
    playing ? 'Pause' : 'Play');

  $effect(() => {
    queue.currentTrack?.queueEntryId;
    cancelScrub();
  });

  $effect(() => {
    const youtubeId = coverSourceId;
    let active = true;
    localCoverUrl = null;

    if (coverPath && youtubeId) {
      covers
        .load(youtubeId)
        .then((url) => {
          if (active && url) localCoverUrl = url;
        })
        .catch((error) => {
          if (active) console.error('Could not load artwork:', error);
        });
    }

    return () => {
      active = false;
    };
  });

  function toggleFavorite(): void {
    if (queue.currentTrack) library.toggleFavorite(queue.currentTrack);
  }

  async function toggleQueue(): Promise<void> {
    if (desktop.mini) {
      await desktop.toggleMini();
      if (desktop.mini) return;
      await tick();
    }
    if (queueDocked) {
      document.querySelector<HTMLElement>('[data-queue-docked] button')?.focus({ preventScroll: true });
    } else queue.toggleDrawer();
  }

  function toggleMute(): void {
    if (player.volume === 0) {
      player.setVolume(previousVolume > 0 ? previousVolume : 80);
    } else {
      previousVolume = player.volume;
      player.setVolume(0);
    }
  }

  function handleVolumeInput(event: Event): void {
    const value = Number((event.currentTarget as HTMLInputElement).value);
    if (value > 0) previousVolume = value;
    player.setVolume(value);
  }

  function updateScrub(seconds: number): void {
    if (!isScrubbing) scrubTrack = queue.currentTrack;
    scrubTime = seconds;
    isScrubbing = true;
  }

  function handleScrubInput(event: Event): void {
    updateScrub(Number((event.currentTarget as HTMLInputElement).value));
  }

  function handleSeekKeydown(event: KeyboardEvent): void {
    const backward = event.key === 'ArrowLeft' || event.key === 'ArrowDown';
    const forward = event.key === 'ArrowRight' || event.key === 'ArrowUp';
    if ((!backward && !forward) || event.altKey || event.ctrlKey || event.metaKey) return;

    // Keep one-second keyboard steps while the thumb and pointer use fractional seconds.
    event.preventDefault();
    updateScrub(Math.min(seekMax, Math.max(0, seekTime + (forward ? 1 : -1))));
    commitScrub();
  }

  function cancelScrub(): void {
    isScrubbing = false;
    scrubTrack = null;
  }

  function commitScrub(): void {
    if (!isScrubbing) return;
    const seconds = scrubTime;
    const expectedTrack = scrubTrack;
    const canCommit = expectedTrack && queue.currentTrack?.queueEntryId === expectedTrack.queueEntryId;
    cancelScrub();
    if (canCommit && Number.isFinite(seconds)) {
      void queue.seek(seconds, expectedTrack);
    }
  }

  function formatTime(seconds: number): string {
    if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
    const mins = Math.floor(seconds / 60);
    const secs = Math.floor(seconds % 60);
    return `${mins}:${secs.toString().padStart(2, '0')}`;
  }
</script>

<svelte:window bind:innerWidth={width} />
{#snippet artwork()}
  <div
    class="player-art flex size-11 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-linear-to-br from-emerald-700 to-zinc-900 text-emerald-200"
  >
    <ArtworkImage
      sources={[localCoverUrl, displayTrack?.coverUrl]}
      youtubeId={displayTrack?.youtubeId}
      alt="Album art"
      loading="eager"><Music2 class="h-5 w-5" /></ArtworkImage
    >
  </div>
{/snippet}
{#snippet trackTitle()}
  <div class="player-title min-w-0 flex-1">
    <h3 class="flex min-w-0 items-start gap-1 text-sm font-semibold">
      <span class="min-w-0 truncate"
        >{displayTrack
          ? preferences.displayTitle(displayTrack)
          : 'No Track Selected'}</span
      >
      {#if queue.currentTrack}<TrackAvailability track={queue.currentTrack} />{/if}
    </h3>
    <p class="mt-0.5 truncate text-xs text-zinc-400">
      {displayTrack
        ? displayTrack.artist?.trim() || 'Unknown Artist'
        : 'Select a track to play'}
    </p>
  </div>
{/snippet}
{#snippet favoriteButton()}
  <button
    onclick={toggleFavorite}
    disabled={!queue.currentTrack}
    aria-label={isFavorite ? 'Remove from favorites' : 'Add to favorites'}
    aria-pressed={isFavorite}
    title="Favorite"
    class="player-favorite icon-button"
    class:text-emerald-400={isFavorite}
  >
    <Heart class="h-4.5 w-4.5" fill={isFavorite ? 'currentColor' : 'none'} />
  </button>
{/snippet}
{#snippet queueButton()}
  {#if !queueDocked}
    <button
      onclick={() => void toggleQueue()}
      aria-label="Toggle Queue"
      title="Queue"
      aria-pressed={queue.isDrawerOpen}
      class="icon-button"
      class:ml-1={!expanded}
      class:text-emerald-400={queue.isDrawerOpen}><ListMusic class="h-5 w-5" /></button
    >
  {/if}
{/snippet}
{#snippet actionsButton()}
  <button
    class="icon-button"
    aria-label="Track actions"
    title="Track actions"
    aria-haspopup="menu"
    disabled={!queue.currentTrack}
    onclick={(event) => {
      if (queue.currentTrack) trackMenu(event, queue.currentTrack);
    }}><MoreHorizontal class="h-5 w-5" /></button
  >
{/snippet}
{#snippet playbackControls()}
  <div class="player-controls flex items-center justify-center gap-1">
    <button
      onclick={() => queue.toggleShuffle()}
      aria-label={queue.isShuffled ? 'Shuffle on' : 'Shuffle off'}
      title="Shuffle"
      aria-pressed={queue.isShuffled}
      class="icon-button"
      class:text-emerald-400={queue.isShuffled}><Shuffle class="h-4 w-4" /></button
    >
    <button
      onclick={() => void queue.playPrevious()}
      disabled={player.isLoading || queue.isNavigating || !queue.currentTrack}
      aria-label="Previous"
      title="Previous"
      class="icon-button"><SkipBack class="h-4.5 w-4.5 fill-current" /></button
    >
    <button
      onclick={() => void queue.togglePlay()}
      disabled={player.isLoading || queue.isNavigating || !canPlay}
      aria-label={playLabel}
      aria-busy={preparing || player.isBuffering}
      title={playLabel}
      class="primary-play flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-emerald-400 text-zinc-950 hover:bg-emerald-300"
    >
      {#if preparing || player.isBuffering}<LoaderCircle
          class="h-5 w-5 animate-spin"
        />{:else if playing}<Pause class="h-5 w-5 fill-current" />{:else}<Play
          class="ml-0.5 h-5 w-5 fill-current"
        />{/if}
    </button>
    <button
      onclick={() => void queue.playNext()}
      disabled={player.isLoading || queue.isNavigating || !canPlay}
      aria-label="Next"
      title="Next"
      class="icon-button"><SkipForward class="h-4.5 w-4.5 fill-current" /></button
    >
    <button
      onclick={() => queue.cycleRepeat()}
      aria-label={queue.repeatMode === 'off'
        ? 'Repeat off'
        : queue.repeatMode === 'queue'
          ? 'Repeat queue'
          : 'Repeat one'}
      title="Repeat"
      class="icon-button"
      class:text-emerald-400={queue.repeatMode !== 'off'}
    >
      {#if queue.repeatMode === 'one'}<Repeat1 class="h-4 w-4" />{:else}<Repeat
          class="h-4 w-4"
        />{/if}
    </button>
  </div>
{/snippet}
{#snippet seekbar()}
  <div class="player-progress flex min-w-0 items-center gap-2">
    <span class="w-8 shrink-0 text-right font-mono text-[10px] text-zinc-500"
      >{formatTime(duration > 0 ? seekTime : displayTime)}</span
    >
    <input
      type="range"
      min="0"
      max={seekMax}
      step="any"
      value={seekTime}
      disabled={player.isLoading || queue.isNavigating || !queue.currentTrack || duration <= 0}
      oninput={handleScrubInput}
      onchange={commitScrub}
      onpointercancel={cancelScrub}
      onblur={commitScrub}
      onkeydown={handleSeekKeydown}
      aria-label="Track progress"
      class="player-slider min-w-0 flex-1"
      style={`--progress: ${seekProgress}%; --fill-color: #34d399;`}
    />
    <span class="w-8 shrink-0 font-mono text-[10px] text-zinc-500">{formatTime(duration)}</span>
  </div>
{/snippet}
{#snippet playerPanel(full: boolean)}
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<footer
  bind:this={panel}
  role={full ? 'dialog' : undefined}
  aria-modal={full ? true : undefined}
  aria-label={full ? 'Now playing' : 'Music player'}
  transition:fly|global={full ? overlayMotion('player') : { duration: 0 }}
  onkeydown={panelKeydown}
  use:verticalSwipe={{
    enabled: compact,
    onUp: full
      ? undefined
      : () => {
          if (queue.currentTrack) onopen();
        },
    onDown: full ? () => void onclose() : undefined,
    atStart: () => panel.scrollTop <= 0,
  }}
  onscroll={() => contextMenu.closeIfAnchorMoved()}
  class:compact
  class:mobile
  class:expanded={full}
  class="player-bar shrink-0 border-t border-zinc-800 bg-zinc-900 px-3 py-2 select-none sm:px-5"
>
  {#if full}
    <div class="player-heading">
      <button class="icon-button" aria-label="Close full player" onclick={() => void onclose()}
        ><ChevronDown class="h-6 w-6" /></button
      >
      <span class="text-xs font-semibold tracking-widest text-zinc-400 uppercase">Now playing</span>
      {@render actionsButton()}
    </div>
  {/if}
  <div class="player-info flex min-w-0 items-center gap-3">
    {#if full}
      {@render artwork()}
      {@render trackTitle()}
    {:else}
      <div class="player-track relative flex min-w-0 items-center gap-3">
        {#if compact}
          <button
            data-player-opener
            aria-label="Open full player"
            aria-haspopup="dialog"
            disabled={!queue.currentTrack}
            onclick={onopen}
            class="absolute inset-0 z-10 rounded-xl"
          ></button>
        {/if}
        {@render artwork()}
        {@render trackTitle()}
      </div>
    {/if}
    {#if full}
      <div class="player-track-actions flex items-center">
        {@render favoriteButton()}
        {@render queueButton()}
      </div>
    {:else}
      {@render favoriteButton()}
    {/if}
  </div>
  {#if full}
    {@render seekbar()}
    {@render playbackControls()}
  {:else}
    {@render playbackControls()}
    {@render seekbar()}
  {/if}
  {#if !full}
    <div class="player-options flex min-w-0 items-center justify-end">
      <button
        onclick={toggleMute}
        aria-label={player.volume === 0 ? 'Unmute' : 'Mute'}
        title={player.volume === 0 ? 'Unmute' : 'Mute'}
        class="icon-button"
        >{#if player.volume === 0}<VolumeX class="h-4 w-4" />{:else}<Volume2
            class="h-4 w-4"
          />{/if}</button
      >
      <input
        type="range"
        min="0"
        max="100"
        step="1"
        value={player.volume}
        oninput={handleVolumeInput}
        aria-label="Volume"
        class="player-slider min-w-0 flex-1"
        style={`--progress: ${player.volume}%; --fill-color: #a1a1aa;`}
      />
      {@render queueButton()}
      {@render actionsButton()}
    </div>
  {/if}
</footer>
{/snippet}

{#if expanded}
  {@render playerPanel(true)}
{:else}
  {@render playerPanel(false)}
{/if}

<style>
  .player-bar {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-areas: 'info' 'controls' 'progress' 'options';
    gap: 0;
  }
  .player-info {
    grid-area: info;
  }
  .player-controls {
    grid-area: controls;
  }
  .player-progress {
    grid-area: progress;
  }
  .player-options {
    grid-area: options;
    width: min(100%, 268px);
    justify-self: end;
  }
  .player-options input {
    max-width: 128px;
  }
  @media (min-width: 640px) {
    .player-bar {
      grid-template-columns: minmax(0, 1fr) minmax(180px, 240px);
      grid-template-areas: 'info options' 'controls controls' 'progress progress';
      column-gap: 24px;
    }
  }
  @media (min-width: 768px) {
    .player-bar {
      grid-template-columns: minmax(0, 1fr) minmax(228px, 1.2fr) minmax(0, 1fr);
      grid-template-areas: 'info controls options' 'info progress options';
      column-gap: 12px;
    }
  }
  @media (min-width: 1024px) {
    .player-bar {
      grid-template-columns: minmax(0, 1fr) minmax(260px, 1.4fr) minmax(0, 1fr);
      grid-template-areas: 'info controls options' 'info progress options';
      column-gap: 24px;
    }
  }
  .player-bar:not(.compact, .expanded) .player-art {
    width: 3.25rem;
    height: 3.25rem;
  }
  .compact:not(.expanded) {
    grid-template-columns: minmax(0, 1fr) 44px;
    grid-template-areas: 'info controls';
    column-gap: 8px;
    padding-bottom: max(8px, env(safe-area-inset-bottom));
  }
  .compact:not(.expanded) .player-info {
    gap: 8px;
  }
  .compact:not(.expanded) .player-controls > button:not(.primary-play),
  .compact:not(.expanded) .player-progress,
  .compact:not(.expanded) .player-options {
    display: none;
  }
  .compact:not(.expanded) .player-favorite {
    display: none;
  }
  @media (min-width: 375px) {
    .compact:not(.expanded) .player-favorite {
      display: inline-flex;
    }
  }
  .mobile.compact:not(.expanded) {
    padding-bottom: 8px;
  }
  .mobile.compact:not(.expanded) .player-favorite {
    display: inline-flex;
  }
  .compact:not(.expanded) {
    touch-action: pan-x;
  }
  .expanded {
    position: fixed;
    inset: var(--chrome-top, 44px) 0 0;
    /* Keep the player below drawers (40) and action menus/dialogs (50). */
    z-index: 30;
    overflow-y: auto;
    overscroll-behavior: none;
    grid-template-columns: minmax(0, 560px);
    grid-template-areas: 'heading' 'info' 'progress' 'controls';
    align-content: start;
    justify-content: center;
    gap: clamp(8px, 2dvh, 20px);
    padding: 12px max(20px, env(safe-area-inset-right)) max(16px, env(safe-area-inset-bottom))
      max(20px, env(safe-area-inset-left));
    background: radial-gradient(ellipse at top, #12382f, #09090b 70%);
    border: 0;
  }
  .player-heading {
    grid-area: heading;
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .expanded .player-info {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    column-gap: 12px;
    row-gap: clamp(16px, 3dvh, 28px);
  }
  .expanded .player-art {
    grid-column: 1 / -1;
    justify-self: center;
    width: min(100%, 320px);
    height: auto;
    aspect-ratio: 1;
    border-radius: 20px;
    box-shadow: 0 16px 48px #0005;
  }
  .expanded .player-art :global(svg) {
    width: 30%;
    height: 30%;
  }
  .expanded .player-title h3 {
    font-size: clamp(16px, 3vw, 24px);
  }
  .expanded .player-title p {
    font-size: 14px;
  }
  .expanded .player-controls {
    gap: 8px;
  }
  .expanded .primary-play {
    width: 56px;
    height: 56px;
  }
  .player-slider {
    --thumb-size: 12px;
    appearance: none;
    height: 24px;
    border: none;
    border-radius: 99px;
    cursor: pointer;
    background: linear-gradient(
      to right,
      var(--fill-color) var(--progress),
      #3f3f46 var(--progress)
    );
    /* Align the rail endpoints with the native thumb's center at min and max. */
    background-size: calc(100% - var(--thumb-size)) 4px;
    background-position: center;
    background-repeat: no-repeat;
  }
  .player-slider::-webkit-slider-runnable-track {
    height: 4px;
    background: transparent;
  }
  .player-slider::-webkit-slider-thumb {
    appearance: none;
    width: var(--thumb-size);
    height: var(--thumb-size);
    margin-top: calc((4px - var(--thumb-size)) / 2);
    border-radius: 50%;
    background: #fafafa;
  }
  .player-slider::-moz-range-track {
    height: 4px;
    background: transparent;
  }
  .player-slider::-moz-range-thumb {
    width: var(--thumb-size);
    height: var(--thumb-size);
    border: none;
    border-radius: 50%;
    background: #fafafa;
  }
</style>
