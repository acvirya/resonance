import { untrack } from 'svelte';
import { player } from './player.svelte';
import { queue } from './queue.svelte';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { trackIdentity } from '$lib/services/tracks';

/** Prepare one next source only in the last twenty seconds of actual playback. */
export function connectPlaybackPreparation(): () => void {
  const release = $effect.root(() => {
    // Recompute queue identity only when its contents change, never on time updates.
    const identity = $derived(
      JSON.stringify([
        queue.queue.map((track) => [track.queueEntryId, trackIdentity(track)]),
        queue.isShuffled,
        queue.repeatMode,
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
      const remaining = (current?.duration ?? 0) - player.currentTime;
      const nearEnd = current && current.duration > 0 && remaining > 0 && remaining <= 20;
      const active = player.isPlaying && !player.isLoading && !player.isBuffering;
      const buffering = player.isBuffering;
      const online = connectivity.online;
      const navigating = queue.isNavigating;
      const finished = player.isFinished;
      untrack(() => {
        if (navigating || finished) return;
        if (buffering && nearEnd && online) return;
        if (nearEnd && active && queue.repeatMode === 'off') queue.radio.prepareLocal(current, false);
        if (!nearEnd || !active || !online) {
          player.cancelPreparation();
          return;
        }
        const next = queue.peekNext();
        if (next) player.prepareNext(next);
        else player.cancelPreparation();
      });
    });
  });
  return () => {
    release();
    player.cancelPreparation();
  };
}
