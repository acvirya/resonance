import { untrack } from 'svelte';
import { player } from './player.svelte';
import { queue } from './queue.svelte';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { library } from '$lib/stores/library.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import { trackIdentity } from '$lib/services/tracks';

/** Prepare one next source after the current audio is complete and cooled down. */
export function connectPlaybackPreparation(): () => void {
  const release = $effect.root(() => {
    // Recompute queue identity only when its contents change, never on time updates.
    const identity = $derived(
      JSON.stringify([
        queue.queue.map((track) => [track.queueEntryId, trackIdentity(track)]),
        queue.isShuffled,
        queue.repeatMode,
        preferences.value.prebuffer,
        queue.currentTrack ? queue.currentTrack.queueEntryId : null,
      ]),
    );
    $effect(() => {
      identity;
      untrack(() => player.cancelPreparation());
    });
    $effect(() => {
      identity;
      queue.radio.suggestions;
      const current = queue.currentTrack;
      const duration = player.duration || current?.duration || 0;
      const remaining = duration - player.currentTime;
      const atEnd = current && duration > 0 && remaining <= 0 && player.isPlaying;
      const size = preferences.value.prebuffer;
      const inWindow = current && (size.mode === 'full' || (remaining > 0 && remaining <= player.prebufferLead));
      const ready = player.canPrebuffer;
      const active = player.isPlaying && !player.isLoading && !player.isBuffering;
      const buffering = player.isBuffering;
      const online = connectivity.online;
      const navigating = queue.isNavigating;
      const finished = player.isFinished;
      untrack(() => {
        if (navigating || finished) return;
        // WebView2 reports the final timeupdate before pause/ended. Keep the
        // existing decoder for the handoff, without starting a new preload.
        if (atEnd && online) return;
        // Pausing a track must not discard a full transfer or trigger another one.
        if (size.mode === 'full' && current && online && !active) return;
        if (buffering && inWindow && online) return;
        if (!inWindow || !active || !online) {
          player.cancelPreparation();
          return;
        }
        if (!ready) {
          if (current.youtubeId) player.checkPrebufferSource(current.youtubeId);
          return;
        }
        if (queue.repeatMode === 'off') queue.radio.prepareLocal(current, false);
        const next = queue.peekNext();
        // Repeat and duplicate occurrences can point to the audio already in the decoder.
        if (next && !player.isLoaded(next) && !library.snapshot(next).downloaded) player.prepareNext(next, size);
        else player.cancelPreparation();
      });
    });
  });
  return () => {
    release();
    player.cancelPreparation();
  };
}
