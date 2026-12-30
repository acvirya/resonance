import { library } from '$lib/stores/library.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { queue } from '$lib/playback/queue.svelte';
import { online } from '$lib/stores/online.svelte';
import { cachedArtistCatalogues } from '$lib/stores/artist-search.svelte';
import { homeDiscovery } from '$lib/recommendation/home-discovery.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import type { Track } from '$lib/types/music';
import { cataloguePageSize, lookupCatalogue } from './catalogue-query';
import { homeMixes } from '$lib/recommendation/home.svelte';

export function removeOfflineCandidates(tracks: Track[]): void {
  const removed = tracks.filter((track) => track.inLibrary === false);
  if (!removed.length) return;
  queue.radio.removeLocalCandidates(removed);
  homeMixes.removeTracks(removed.flatMap((track) => track.youtubeId ?? []));
}

export function replaceCatalogueTrack(track: Track): void {
  library.applyTrack(track);
  online.replaceTrack(track);
  playlists.replaceTrack(track);
  refreshSessionTracks((item) => (item.id === track.id ? track : item));
}

function refreshSessionTracks(project: (track: Track) => Track): void {
  queue.refreshTracks(project);
  homeDiscovery.tracks = homeDiscovery.tracks.map(project);
  for (const catalogue of cachedArtistCatalogues())
    catalogue.results = catalogue.results.map(project);
}

const metadataReads = new Map<string, symbol>();

export async function refreshMetadataTrack(youtubeId: string): Promise<void> {
  const id = `youtube:${youtubeId}`;
  const before = library.rememberedTrack(id);
  const request = Symbol();
  metadataReads.set(id, request);
  try {
    const [track] = await lookupCatalogue([youtubeId]);
    // Both later metadata events and explicit catalogue mutations take precedence.
    if (metadataReads.get(id) !== request || library.rememberedTrack(id) !== before) return;
    if (track?.id === id) replaceCatalogueTrack(track);
  } finally {
    if (metadataReads.get(id) === request) metadataReads.delete(id);
  }
}

/** Refresh only materialized views; never load the complete native catalogue into the UI. */
export async function refreshCatalogue(changed?: Track[], removed?: Track[]): Promise<void> {
  const playlistRefresh = removed ? playlists.refreshAfterRemoval(removed) : playlists.hydrate();
  await finishRefreshes([playlistRefresh, refreshCatalogueTracks(changed, { reconcileDownloads: !removed })]);
}

async function finishRefreshes(reads: Promise<void>[]): Promise<void> {
  const results = await Promise.allSettled(reads);
  const failure = results.find((result) => result.status === 'rejected');
  if (failure) throw failure.reason;
}

export function refreshCatalogueTracks(
  changed?: Track[],
  { reconcileDownloads = true } = {},
): Promise<void> {
  return finishRefreshes([refreshTrackViews(changed, reconcileDownloads), preferences.refreshCacheStatus()]);
}

async function refreshTrackViews(changed: Track[] | undefined, reconcileDownloads: boolean): Promise<void> {
  const updated = new Map(changed?.map((track) => [track.id, track]));
  if (!changed) {
    const visible = [
      ...library.rememberedTracks(),
      ...library.recentTracks,
      ...queue.queue,
      ...queue.sessionHistory,
      ...queue.radio.suggestions,
      ...online.results,
      ...homeDiscovery.tracks,
      ...cachedArtistCatalogues().flatMap((catalogue) => catalogue.results),
      ...(queue.currentTrack ? [queue.currentTrack] : []),
    ];
    const unique = [...new Map(visible.map((track) => [track.id, track])).values()];
    for (let offset = 0; offset < unique.length; offset += cataloguePageSize) {
      for (const track of await library.hydrate(unique.slice(offset, offset + cataloguePageSize)))
        updated.set(track.id, track);
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    removeOfflineCandidates([...updated.values()]);
    library.revision++;
  }
  const replace = (track: Track): Track => {
    const saved = updated.get(track.id);
    return saved
      ? { ...library.snapshot(saved), queueEntryId: track.queueEntryId }
      : track;
  };
  library.recentTracks = library.recentTracks.map(replace);
  refreshSessionTracks(replace);
  online.results = online.results.map(replace);
  // Intentional removal leaves a completed history entry, even after deleting its file.
  if (!reconcileDownloads) return;
  const { downloads } = await import('$lib/downloads/downloads.svelte');
  await downloads.reconcile(changed ? updated : undefined);
}
