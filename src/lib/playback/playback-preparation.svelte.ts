import { invoke } from '@tauri-apps/api/core';
import { lookupAvailableAudio } from '$lib/services/catalogue-query';
import { reservationSeconds } from './prebuffer';
import { untrack } from 'svelte';
import { player } from './player.svelte';
import { queue } from './queue.svelte';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { library } from '$lib/stores/library.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import { trackIdentity } from '$lib/services/tracks';

let revision = Date.now();

function reserve(seconds: number): void {
  void invoke('reserve_youtube_stream', { revision: ++revision, seconds }).catch(() => {});
}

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
    // Carry a reservation across the queue handoff until the new audio is complete.
    let heldFor: string | undefined;
    const reservation = $derived.by(() => {
      identity;
      if (!connectivity.online) return '';
      const current = queue.currentTrack;
      if (queue.isNavigating || player.isLoading) return heldFor ? 'handoff' : '';
      if (!current || !player.isPlaying || player.isFinished) return '';
      if (heldFor === current.youtubeId && !player.complete) return 'handoff';
      const next = queue.peekNext();
      if (!next?.youtubeId || player.isLoaded(next) || library.snapshot(next).downloaded) return '';
      const remaining = (player.duration || current.duration || 0) - player.currentTime;
      const status = player.preparationStatus;
      if (!reservationSeconds(preferences.value.prebuffer, remaining, status)) return '';
      // A successful preparation is now local, but still needs the final window.
      return status === 'ready' || status === 'pending' ? 'hold:' + next.youtubeId : 'check:' + next.youtubeId;
    });
    $effect(() => {
      if (!reservation) {
        heldFor = undefined;
        return;
      }
      const [action, id] = reservation.split(':');
      let cancelled = false;
      let renewal: ReturnType<typeof setInterval> | undefined;
      const hold = () => {
        if (cancelled) return;
        if (id) heldFor = id;
        reserve(30);
        renewal = setInterval(() => reserve(30), 15_000);
      };
      if (action === 'check') {
        heldFor = undefined;
        void lookupAvailableAudio([id]).then((available) => {
          if (!available.has(id)) hold();
        }, hold);
      } else hold();
      return () => {
        cancelled = true;
        clearInterval(renewal);
        reserve(0);
      };
    });
    $effect(() => {
      identity;
      queue.radio.suggestions;
      const current = queue.currentTrack;
      const duration = player.duration || current?.duration || 0;
      const remaining = duration - player.currentTime;
      const enabled = preferences.value.prebuffer;
      const ready = player.canPrebuffer;
      const active = player.isPlaying && !player.isLoading && !player.isBuffering;
      const online = connectivity.online;
      const navigating = queue.isNavigating;
      const finished = player.isFinished;
      untrack(() => {
        if (navigating || finished) return;
        if (!current || !active || !online) return;
        if (queue.repeatMode === 'off') queue.radio.prepareLocal(current, false);
        if (remaining <= 0) return;
        if (!enabled || !ready) {
          if (current.youtubeId && (enabled || heldFor === current.youtubeId)) {
            player.checkPrebufferSource(current.youtubeId);
          }
          return;
        }
        const next = queue.peekNext();
        // Repeat and duplicate occurrences can point to the audio already in the decoder.
        if (next && !player.isLoaded(next) && !library.snapshot(next).downloaded) player.prepareNext(next);
        else player.cancelPreparation();
      });
    });
  });
  return () => {
    release();
    player.cancelPreparation();
  };
}
