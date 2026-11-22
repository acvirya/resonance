import type { Track } from '$lib/types/music';
export function trackIdentity(track: Track): string {
  if (track.source === 'bilibili') return track.id;
  return `youtube:${track.youtubeId ?? ''}`;
}
export function isPlayable(track: Track | null | undefined): track is Track {
  if (!track) return false;
  return track.source === 'bilibili'
    ? /^bilibili:BV[A-Za-z0-9]{10}$/.test(track.id)
    : track.source === 'youtube' && /^[\w-]{11}$/.test(track.youtubeId ?? '');
}

export function isBilibiliLink(query: string): boolean {
  try {
    return ['bilibili.com', 'www.bilibili.com', 'm.bilibili.com'].includes(new URL(query).hostname);
  } catch {
    return false;
  }
}
