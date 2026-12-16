import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

interface HomeCatalogue {
  recent: Track[];
  recentlyAdded: Track[];
}

interface ListeningPeriod {
  listenedMs: number;
  uniqueTracks: number;
  activeDays: number;
}

interface HomeListening {
  onRepeat: Track[];
  rediscover: { track: Track; lastPlayedAt: number | null }[];
  week: {
    current: ListeningPeriod;
    completedDays: ListeningPeriod | null;
    previous: ListeningPeriod | null;
  };
}

export interface HomeTrack {
  track: Track;
  reason?: string;
}

export function pickHomeTracks(items: HomeTrack[], seen: Set<string>): HomeTrack[] {
  const result = [];
  for (const item of items) {
    const id = item.track.youtubeId ?? item.track.id;
    if (seen.has(id)) continue;
    seen.add(id);
    result.push(item);
    if (result.length === 6) break;
  }
  return result;
}

export function listeningTime(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  const minutes = Math.floor(seconds / 60);
  if (minutes >= 60) return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
  return minutes ? `${minutes}m` : `${seconds}s`;
}

export function rediscoverReason(lastPlayedAt: number | null, timestamp: number): string {
  if (!lastPlayedAt) return 'Saved, never played';
  const days = Math.floor((timestamp - lastPlayedAt) / 86_400_000);
  return `Not played in ${Math.max(1, Math.floor(days / 7))} weeks`;
}

class HomeData {
  catalogue = $state.raw<HomeCatalogue>();
  listening = $state.raw<HomeListening | null>();
  private cataloguePending: Promise<void> | undefined;
  private listeningPending: Promise<void> | undefined;

  refreshCatalogue(): Promise<void> {
    return this.cataloguePending ??= invoke<HomeCatalogue>('home_catalogue')
      .then((data) => { this.catalogue = data; })
      .catch(() => {})
      .finally(() => { this.cataloguePending = undefined; });
  }

  refreshListening(): Promise<void> {
    return this.listeningPending ??= invoke<HomeListening | null>('home_listening')
      .then((data) => { this.listening = data; })
      .catch(() => { this.listening = null; })
      .finally(() => { this.listeningPending = undefined; });
  }
}

export const home = new HomeData();
