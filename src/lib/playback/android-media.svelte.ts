import { untrack } from 'svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import { library } from '$lib/stores/library.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { recordError } from '$lib/services/error-log';
import { player } from './player.svelte';
import { queue } from './queue.svelte';

type MediaControl = { action?: string; position?: number };

export function getAndroidMediaBridge() {
  return (window as Window & { resonanceMedia?: { postMessage(message: string): void } })
    .resonanceMedia;
}

export function connectAndroidMedia(): () => void {
  const bridge = getAndroidMediaBridge();
  if (!bridge) return () => {};

  let published = false;
  const release = $effect.root(() => {
    const timeBucket = $derived(Math.floor(player.currentTime / 5));
    $effect(() => {
      timeBucket;
      const current = queue.currentTrack;
      const loading = queue.loadingTrack;
      const occurrence = loading ?? current;
      const track = occurrence && library.snapshot(occurrence);
      const title = track && preferences.displayTitle(track);
      const state = loading || player.isLoading || player.isBuffering ||
        (queue.isNavigating && player.isFinished && !player.error)
        ? 'buffering'
        : player.isPlaying ? 'playing' : 'paused';
      if (!title) {
        if (published) bridge.postMessage('{}');
        published = false;
        return;
      }
      if (state === 'paused' && !published) return;
      published = true;
      const startingNewTrack = loading && loading.queueEntryId !== current?.queueEntryId;
      const duration = startingNewTrack || !player.isLoaded(current)
        ? track.duration : player.duration || track.duration;
      const position = startingNewTrack ? 0 : untrack(() => player.currentTime);
      bridge.postMessage(JSON.stringify({
        title,
        artist: track.artist?.trim() || 'Unknown Artist',
        duration: Math.round(duration * 1000),
        position: Math.round((duration > 0 ? Math.min(position, duration) : position) * 1000),
        state,
      }));
    });
  });

  function control(event: Event) {
    const { action, position } = (event as CustomEvent<MediaControl>).detail ?? {};
    let operation: Promise<boolean> | undefined;
    switch (action) {
      case 'play':
        if (!player.isPlaying && !player.isLoading && !player.isBuffering) operation = queue.togglePlay();
        break;
      case 'pause':
        if (player.isPlaying || player.isLoading || player.isBuffering) operation = player.pause();
        break;
      case 'previous':
        operation = queue.playPrevious();
        break;
      case 'next':
        operation = queue.playNext();
        break;
      case 'seek':
        if (typeof position === 'number') operation = queue.seek(position / 1000);
        break;
    }
    void operation?.catch((cause) => {
      recordError('Android media controls', cause, action);
      toasts.show(cause, 'error', undefined, false);
    });
  }
  function error(event: Event) {
    const { message } = (event as CustomEvent<{ message: string }>).detail;
    recordError('Android media controls', message);
    toasts.show(message, 'error', undefined, false);
  }
  window.addEventListener('resonance:media-control', control);
  window.addEventListener('resonance:media-error', error);
  return () => {
    release();
    if (published) bridge.postMessage('{}');
    window.removeEventListener('resonance:media-control', control);
    window.removeEventListener('resonance:media-error', error);
  };
}
