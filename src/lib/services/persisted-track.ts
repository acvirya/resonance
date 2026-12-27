import type { Track } from '$lib/types/music';
import { isPlayable } from './tracks';
import { localizedTrackTitles } from './track-titles';

/** Keep identities and display metadata, never private paths or expiring stream/proxy URLs. */
export function persistedTrack(value: unknown): Track | null {
  if (!value || typeof value !== 'object') return null;
  const track = value as Track;
  if (!isPlayable(track) || typeof track.title !== 'string') return null;
  const result: Track = {
    id: `youtube:${track.youtubeId}`,
    youtubeId: track.youtubeId,
    source: 'youtube',
    title: track.title.slice(0, 4096),
    duration: Number.isFinite(track.duration) && track.duration > 0 ? track.duration : 0,
  };
  if (typeof track.queueEntryId === 'string' && /^[\w-]{1,100}$/.test(track.queueEntryId))
    result.queueEntryId = track.queueEntryId;
  if (typeof track.rawTitle === 'string') result.rawTitle = track.rawTitle.slice(0, 4096);
  if (typeof track.musicMetadata === 'boolean') result.musicMetadata = track.musicMetadata;
  if (typeof track.musicTitleAvailable === 'boolean')
    result.musicTitleAvailable = track.musicTitleAvailable;
  const titles = localizedTrackTitles(track);
  if (Array.isArray(titles) && titles.length) {
    const safeTitles = titles.slice(0, 20).flatMap((title) => {
      if (typeof title?.name !== 'string' || typeof title.textLanguage !== 'string') return [];
      return [{ name: title.name.slice(0, 500), textLanguage: title.textLanguage.slice(0, 80) }];
    });
    if (safeTitles.length) result.sessionTitles = safeTitles;
  }
  for (const key of ['artist', 'album'] as const)
    if (
      typeof track[key] === 'string' &&
      (key !== 'artist' || track.rawTitle || track.musicMetadata)
    )
      result[key] = track[key].slice(0, 4096);
  if (typeof track.coverUrl === 'string') {
    try {
      const url = new URL(track.coverUrl);
      if (
        url.protocol === 'https:' &&
        !url.port &&
        !url.username &&
        !url.password &&
        /(^|\.)(ytimg\.com|googleusercontent\.com|ggpht\.com)$/.test(url.hostname)
      )
        result.coverUrl = url.href;
    } catch {
      /* Display metadata is optional. */
    }
  }
  return result;
}
