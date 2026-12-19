import { untrack } from 'svelte';
import { preferences } from '$lib/stores/preferences.svelte';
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
      const track = loading ?? current;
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
      const sample = loading && loading.queueEntryId !== current?.queueEntryId
        ? { duration: track.duration, position: 0 }
        : untrack(() => player.playbackSample());
      bridge.postMessage(JSON.stringify({
        title,
        artist: track.artist?.trim() || 'Unknown Artist',
        duration: Math.round((sample.duration || track.duration) * 1000),
        position: Math.round(sample.position * 1000),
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
