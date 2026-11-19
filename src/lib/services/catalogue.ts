import { library } from '$lib/stores/library.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { queue } from '$lib/stores/queue.svelte';
import { online } from '$lib/stores/online.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import type { Track } from '$lib/types/music';
import { cataloguePageSize } from './catalogue-query';

export function replaceCatalogueTrack(updated: Track): void {
  library.replaceTrack(updated);
  online.replaceTrack(updated);
  playlists.replaceTrack(updated);
  queue.queue = queue.queue.map((track) =>
    track.id === updated.id ? { ...updated, queueEntryId: track.queueEntryId } : track,
  );
  if (queue.currentTrack?.id === updated.id)
    queue.currentTrack = { ...updated, queueEntryId: queue.currentTrack.queueEntryId };
}

/** Refresh only materialized views; never load the complete native catalogue into the UI. */
export async function refreshCatalogue(): Promise<void> {
  await playlists.hydrate();
  const visible = [
    ...library.recentTracks,
    ...queue.queue,
    ...online.results,
    ...(queue.currentTrack ? [queue.currentTrack] : []),
  ];
  const unique = [...new Map(visible.map((track) => [track.id, track])).values()];
  const updated = new Map<string, Track>();
  for (let offset = 0; offset < unique.length; offset += cataloguePageSize) {
    for (const track of await library.hydrate(unique.slice(offset, offset + cataloguePageSize)))
      updated.set(track.id, track);
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  const replace = (track: Track): Track => ({
    ...track,
    ...library.snapshot(updated.get(track.id) ?? track),
    queueEntryId: track.queueEntryId,
  });
  library.recentTracks = library.recentTracks.map(replace);
  queue.queue = queue.queue.map(replace);
  if (queue.currentTrack) queue.currentTrack = replace(queue.currentTrack);
  online.results = online.results.map(replace);
  library.revision++;
  const { downloads } = await import('$lib/stores/downloads.svelte');
  await downloads.reconcile();
  await preferences.refreshCacheStatus();
}
