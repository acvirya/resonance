import { untrack } from 'svelte';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { recordError } from '$lib/services/error-log';
import { queue } from './queue.svelte';
import { player } from './player.svelte';
import { library } from '$lib/stores/library.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { recommendationPreferences } from '$lib/recommendation/settings.svelte';
import { eligibleLocalCandidateIds } from '$lib/recommendation/local-candidates';
import {
  changedPlaybackChunks,
  readPlaybackCheckpoint,
  readPlaybackSnapshot,
  savePlaybackCheckpoint,
  savePlaybackQueue,
  selectPlaybackCheckpoint,
  type PlaybackCheckpoint,
  type SavedQueue,
} from './playback-session';
import type { Track } from '$lib/types/music';
import { initializeEventHistory } from '$lib/events/history';

const QUEUE_WRITE_RETRY_MS = 1000;

// Keep transitions ordered even when a cached track starts before IPC returns.
let taskUpdates = Promise.resolve();
function updatePlaybackTask(session: string, status: string) {
  taskUpdates = taskUpdates
    .then(() => invoke<void>('update_playback_task', { session, status }))
    .catch((error) => recordError('Playback task', error));
}

/** Connect once per app shell; route changes leave the playback session untouched. */
export function connectPlaybackSession(): () => void {
  initializeEventHistory();
  let ready = $state(false);
  let disposed = false;
  let reported = false;
  let pending: { tracks: Track[]; state: PlaybackCheckpoint; retrying: boolean } | null = null;
  let published: SavedQueue | null = null;
  let skipInitialWrite: Track[] | null = null;
  let writing = false;
  let retryTimer: ReturnType<typeof setTimeout> | undefined;
  function report(error: unknown) {
    if (!reported) toasts.show(`Could not save or restore the playback session: ${String(error)}`);
    reported = true;
  }
  async function writeQueue(tracks: Track[], retrying = false) {
    clearTimeout(retryTimer);
    pending = { tracks, state: capture(), retrying };
    if (writing) return;
    writing = true;
    try {
      while (pending && !disposed) {
        const next = pending;
        pending = null;
        try {
          published = await savePlaybackQueue(
            next.tracks,
            () => (next.tracks === queue.queue ? capture() : next.state),
            published,
          );
          checkpoint();
        } catch (error) {
          if (disposed || pending || next.tracks !== queue.queue) continue;
          if (next.retrying) {
            report(error);
          } else {
            retryTimer = setTimeout(() => {
              if (!disposed && next.tracks === queue.queue) void writeQueue(next.tracks, true);
            }, QUEUE_WRITE_RETRY_MS);
          }
        }
      }
    } finally {
      writing = false;
    }
  }
  function capture(): PlaybackCheckpoint {
    return {
      currentTrack: queue.currentTrack,
      currentTime: player.currentTime,
      volume: player.volume,
      isShuffled: queue.isShuffled,
      repeatMode: queue.repeatMode,
      history: queue.sessionHistory,
      wasPlaying: player.isPlaying,
      queueEmpty: queue.queue.length === 0,
      queueId: queue.queueId,
      radio: queue.queue.length ? queue.radio.snapshot() : undefined,
    };
  }
  function checkpoint() {
    if (!ready || disposed || published?.tracks !== queue.queue) return;
    try {
      savePlaybackCheckpoint({
        ...capture(),
        queueRevision: published.revision,
        metadataRevision: published.metadataRevision,
      });
    } catch (error) {
      report(error);
    }
  }
  const release = $effect.root(() => {
    if (isTauri()) {
      let previous = '';
      $effect(() => {
        const session = player.taskSession;
        const state = player.playbackState;
        const status = state === 'error' ? 'failed'
          : state === 'paused' || state === 'idle' ? (player.isFinished ? 'ended' : 'stopped')
          : state;
        const key = session + status;
        if (key === previous) return;
        previous = key;
        updatePlaybackTask(session, status);
      });
    }
    const timeBucket = $derived(Math.floor(player.currentTime / 5));
    $effect(() => {
      if (!ready) return;
      const tracks = queue.queue;
      if (tracks !== published?.tracks && tracks !== skipInitialWrite)
        untrack(() => void writeQueue(tracks));
    });
    $effect(() => {
      if (!ready) return;
      // Time updates save at most once per five seconds. Other changes flush immediately.
      const state = [
        queue.currentTrack,
        queue.sessionHistory,
        queue.queue,
        queue.isShuffled,
        queue.repeatMode,
        queue.radio.suggestions,
        queue.radio.mode,
        queue.radio.revision,
        player.volume,
        player.isPlaying,
        timeBucket,
      ];
      void state;
      untrack(checkpoint);
      untrack(() => queue.checkpointEvents());
    });
  });
  void (async () => {
    try {
      const startingQueue = queue.queue;
      let readFailed = false;
      const snapshot = await readPlaybackSnapshot().catch((error) => {
        report(error);
        readFailed = true;
        return null;
      });
      const saved = selectPlaybackCheckpoint(snapshot, readPlaybackCheckpoint());
      if (saved?.radio?.mode === 'offline') {
        await recommendationPreferences.load().catch(report);
        const radio = saved.radio;
        if (isTauri() && recommendationPreferences.value?.offlineEnabled && radio.suggestions.length) {
          try {
            const eligible = await eligibleLocalCandidateIds(radio.suggestions);
            radio.suggestions = radio.suggestions.filter((track) => eligible.has(track.youtubeId!));
          } catch (error) {
            radio.suggestions = [];
            report(error);
          }
        }
      }
      if (saved?.currentTrack && isTauri()) {
        try {
          [saved.currentTrack] = await library.hydrate([saved.currentTrack]);
        } catch (error) {
          report(error);
        }
      }
      if (disposed) return;
      const restored = saved && queue.restoreSession(snapshot?.tracks ?? [], saved);
      if (restored && snapshot?.checkpoint) {
        published = changedPlaybackChunks(snapshot.tracks, queue.queue)?.length === 0
          ? { ...snapshot, tracks: queue.queue }
          : snapshot;
      } else if (readFailed && (restored || queue.queue === startingQueue)) {
        // Wait for a queue edit before writing after a failed read.
        skipInitialWrite = queue.queue;
      }
      ready = true;
      const navigation = performance.getEntriesByType('navigation')[0] as
        PerformanceNavigationTiming | undefined;
      // Reloads resume the active session; a fresh launch restores it paused.
      if (restored && saved.wasPlaying && navigation?.type === 'reload') void queue.togglePlay(true);
    } catch (error) {
      if (!disposed) {
        report(error);
        ready = true;
      }
    }
  })();
  const flush = () => {
    checkpoint();
    queue.checkpointEvents();
  };
  window.addEventListener('pagehide', flush);
  window.addEventListener('beforeunload', flush);
  document.addEventListener('visibilitychange', flush);
  if (import.meta.hot) import.meta.hot.on('vite:beforeFullReload', flush);
  return () => {
    checkpoint();
    disposed = true;
    clearTimeout(retryTimer);
    release();
    if (isTauri()) updatePlaybackTask(player.taskSession, 'stopped');
    window.removeEventListener('pagehide', flush);
    window.removeEventListener('beforeunload', flush);
    document.removeEventListener('visibilitychange', flush);
    if (import.meta.hot) import.meta.hot.off('vite:beforeFullReload', flush);
  };
}
