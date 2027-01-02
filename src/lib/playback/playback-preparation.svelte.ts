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
    const reservation = $derived.by(() => {
      identity;
      const current = queue.currentTrack;
      if (!current || !player.isPlaying || player.isFinished || !connectivity.online || queue.isNavigating) return '';
      const remaining = (player.duration || current.duration || 0) - player.currentTime;
      const seconds = reservationSeconds(preferences.value.prebuffer.mode, remaining, player.prebufferLead, player.canPrebuffer);
      if (!seconds) return '';
      const next = queue.peekNext();
      if (!next?.youtubeId || player.isLoaded(next) || library.snapshot(next).downloaded) return '';
      return next.youtubeId + ':' + seconds;
    });
    $effect(() => {
      if (!reservation) return;
      const [id, seconds] = reservation.split(':');
      let cancelled = false;
      let renewal: ReturnType<typeof setInterval> | undefined;
      const hold = () => {
        if (cancelled) return;
        reserve(Number(seconds));
        // Renew the bounded lease while waiting for the current transfer or cooldown.
        renewal = setInterval(() => reserve(Number(seconds)), 15_000);
      };
      void lookupAvailableAudio([id]).then((available) => {
        if (!available.has(id)) hold();
      }, hold);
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
