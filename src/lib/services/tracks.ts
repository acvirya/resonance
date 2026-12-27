import type { Track } from '$lib/types/music';

export function isTrack(value: unknown): value is Track {
  if (!value || typeof value !== 'object') return false;
  const t = value as Track;
  return (
    typeof t.id === 'string' &&
    typeof t.title === 'string' &&
    (t.source === 'local' || t.source === 'youtube') &&
    Number.isFinite(t.duration)
  );
}

export function trackIdentity(track: Track): string {
  return `youtube:${track.youtubeId ?? ''}`;
}
export function isPlayable(track: Track | null | undefined): track is Track {
  return track?.source === 'youtube' && typeof track.youtubeId === 'string' && /^[\w-]{11}$/.test(track.youtubeId);
}
