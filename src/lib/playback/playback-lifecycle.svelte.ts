import { untrack } from 'svelte';
import { isTauri } from '@tauri-apps/api/core';
import { queue } from './queue.svelte';
import { player } from './player.svelte';
import { library } from '$lib/stores/library.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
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

/** Connect once per app shell; route changes leave the playback session untouched. */
export function connectPlaybackSession(): () => void {
  let ready = $state(false);
  let disposed = false;
  let reported = false;
  let pending: { tracks: Track[]; state: PlaybackCheckpoint } | null = null;
  let published: SavedQueue | null = null;
  let skipInitialWrite: Track[] | null = null;
  let writing = false;
  function report(error: unknown) {
    if (!reported) toasts.show(`Could not save or restore the playback session: ${String(error)}`);
    reported = true;
  }
  async function writeQueue(tracks: Track[]) {
    pending = { tracks, state: capture() };
    if (writing) return;
    writing = true;
    try {
      while (pending && !disposed) {
        const next = pending;
        pending = null;
        try {
          published = await savePlaybackQueue(
            next.tracks,
            () => (next.tracks === queue.queue && !queue.isPreviewSession ? capture() : next.state),
            published,
          );
          checkpoint();
        } catch (error) {
          report(error);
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
    };
  }
  function checkpoint() {
    if (!ready || disposed || queue.isPreviewSession || published?.tracks !== queue.queue) return;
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
    const timeBucket = $derived(Math.floor(player.currentTime / 5));
    $effect(() => {
      // Preview playback should leave the last saved catalogue session available on restart.
      if (!ready || queue.isPreviewSession) return;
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
        player.volume,
        player.isPlaying,
        timeBucket,
        queue.isPreviewSession,
      ];
      void state;
      untrack(checkpoint);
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
      if (saved?.currentTrack && isTauri()) {
        try {
          [saved.currentTrack] = await library.hydrate([saved.currentTrack]);
        } catch (error) {
          report(error);
        }
      }
      if (disposed) return;
      const restored = saved && queue.restoreSession(snapshot?.tracks ?? [], saved);
      if (
        restored &&
        snapshot?.checkpoint &&
        changedPlaybackChunks(snapshot.tracks, queue.queue)?.length === 0
      ) {
        published = { ...snapshot, tracks: queue.queue };
      } else if (readFailed && (restored || queue.queue === startingQueue)) {
        // Wait for a queue edit before writing after a failed read.
        skipInitialWrite = queue.queue;
      }
      ready = true;
      const navigation = performance.getEntriesByType('navigation')[0] as
        PerformanceNavigationTiming | undefined;
      // Reloads resume the active session; a fresh launch restores it paused.
      if (restored && saved.wasPlaying && navigation?.type === 'reload') void queue.togglePlay();
    } catch (error) {
      if (!disposed) {
        report(error);
        ready = true;
      }
    }
  })();
  const flush = () => checkpoint();
  window.addEventListener('pagehide', flush);
  window.addEventListener('beforeunload', flush);
  document.addEventListener('visibilitychange', flush);
  if (import.meta.hot) import.meta.hot.on('vite:beforeFullReload', flush);
  return () => {
    checkpoint();
    disposed = true;
    release();
    window.removeEventListener('pagehide', flush);
    window.removeEventListener('beforeunload', flush);
    document.removeEventListener('visibilitychange', flush);
    if (import.meta.hot) import.meta.hot.off('vite:beforeFullReload', flush);
  };
}
