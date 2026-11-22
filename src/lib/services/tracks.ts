import type { Track } from '$lib/types/music';
export function trackIdentity(track: Track): string {
  return `youtube:${track.youtubeId ?? ''}`;
}
export function isPlayable(track: Track | null | undefined): track is Track {
  return !!track && track.source === 'youtube' && /^[\w-]{11}$/.test(track.youtubeId ?? '');
}
