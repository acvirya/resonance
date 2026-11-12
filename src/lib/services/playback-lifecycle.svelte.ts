import { untrack } from 'svelte';
import { isTauri } from '@tauri-apps/api/core';
import { queue } from '$lib/stores/queue.svelte';
import { player } from '$lib/stores/player.svelte';
import { library } from '$lib/stores/library.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import {
  readPlaybackCheckpoint,
  readPlaybackQueue,
  savePlaybackCheckpoint,
  savePlaybackQueue,
} from './playback-session';
import type { Track } from '$lib/types/music';

/** Connect once per app shell; route changes leave the playback session untouched. */
export function connectPlaybackSession(): () => void {
  let ready = $state(false);
  let disposed = false;
  let reported = false;
  let pending: Track[] | null = null;
  let writing = false;
  function report(error: unknown) {
    if (!reported) toasts.show(`Sesi playback tidak dapat disimpan/dipulihkan: ${String(error)}`);
    reported = true;
  }
  async function writeQueue(tracks: Track[]) {
    pending = tracks;
    if (writing) return;
    writing = true;
    try {
      while (pending) {
        const next = pending;
        pending = null;
        await savePlaybackQueue(next);
      }
    } catch (error) {
      report(error);
    } finally {
      writing = false;
    }
  }
  function checkpoint() {
    if (!ready) return;
    try {
      savePlaybackCheckpoint({
        currentTrack: queue.currentTrack,
        currentTime: player.currentTime,
        volume: player.volume,
        isShuffled: queue.isShuffled,
        repeatMode: queue.repeatMode,
        history: queue.sessionHistory,
        wasPlaying: player.isPlaying,
        queueEmpty: queue.queue.length === 0,
      });
    } catch (error) {
      report(error);
    }
  }
  const release = $effect.root(() => {
    const timeBucket = $derived(Math.floor(player.currentTime / 5));
    $effect(() => {
      if (ready) void writeQueue(queue.queue);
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
      ];
      void state;
      untrack(checkpoint);
    });
  });
  void (async () => {
    try {
      const saved = readPlaybackCheckpoint();
      const tracks = await readPlaybackQueue().catch((error) => {
        report(error);
        return [];
      });
      if (saved?.currentTrack && isTauri())
        [saved.currentTrack] = await library.hydrate([saved.currentTrack]);
      if (disposed) return;
      const restored = saved && queue.restoreSession(tracks, saved);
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
