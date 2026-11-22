import type { Track } from '$lib/types/music';

export type AutomaticDownloadScope = 'favorites' | 'collections';
export type AutomaticDownloadMode = 'off' | AutomaticDownloadScope;

export function matchesDownloadScope(track: Track, mode: AutomaticDownloadMode): boolean {
  return (
    track.inLibrary === true &&
    (mode === 'collections' || (mode === 'favorites' && track.isFavorite === true))
  );
}
