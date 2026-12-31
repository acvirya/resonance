import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { coalescedRefresh } from '$lib/services/coalesced-refresh';
import { recommendationPreferences } from './settings.svelte';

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

interface HomeTrend {
  labels: string[];
  coveragePercent: number;
}

interface HomeTaste {
  genre: HomeTrend | null;
  mood: HomeTrend | null;
}

export interface HomeTrack {
  track: Track;
  reason?: string;
  date?: string;
}

export interface HomeMix {
  id: string;
  theme: string | null;
  anchors: Track[];
  tracks: Track[];
}

export function homeMixKey(day: string): string | null {
  const config = recommendationPreferences.value;
  return config?.offlineEnabled
    ? `${day}:${config.arousalBelow}:${config.arousalAbove}:${config.minimumSimilarity}:${connectivity.online}` : null;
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

export function visibleHomeMixes(mixes: HomeMix[], seen: Set<string>): HomeMix[] {
  return mixes.flatMap((mix) => {
    const tracks = mix.tracks.filter((track) => !seen.has(track.youtubeId ?? track.id));
    return tracks.length ? [{ ...mix, tracks }] : [];
  });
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
  taste = $state.raw<HomeTaste | null>();
  private catalogueReader = coalescedRefresh(
    () => invoke<HomeCatalogue>('home_catalogue'),
    (data) => { this.catalogue = data; },
  );
  private listeningReader = coalescedRefresh(
    () => invoke<HomeListening | null>('home_listening'),
    (data) => {
      this.listening = data;
    },
  );
  private tastePending: Promise<void> | undefined;
  private tasteCheckedAt = 0;

  refreshCatalogue(): Promise<void> {
    return this.catalogueReader.refresh().catch(() => {});
  }

  refreshListening(): Promise<void> {
    return this.listeningReader.refresh().catch(() => {
      this.listening = null;
    });
  }

  refreshTaste(): Promise<void> | undefined {
    if (Date.now() - this.tasteCheckedAt < 60_000) return;
    return this.tastePending ??= invoke<HomeTaste | null>('home_taste')
      .then((data) => { this.taste = data; })
      .catch(() => { this.taste = null; })
      .finally(() => {
        this.tasteCheckedAt = Date.now();
        this.tastePending = undefined;
      });
  }
}

export const home = new HomeData();

class HomeMixes {
  result = $state.raw<{ key: string; mixes: HomeMix[]; checkedAt: number }>();
  private request: { key: string; token: symbol } | undefined;
  private validations = new Map<string, symbol>();
  private hidden = new Set<string>();

  load(key: string, online: boolean, timestamp: number): void {
    if (this.request?.key === key) return;
    if (this.result?.key === key &&
        (this.result.mixes.length || timestamp - this.result.checkedAt < 60_000)) {
      if (this.request) {
        this.request = undefined;
        this.validations.clear();
      }
      return;
    }
    const token = Symbol();
    this.validations.clear();
    this.hidden.clear();
    this.request = { key, token };
    void invoke<HomeMix[]>('home_mixes', { online }).then((mixes) => {
      if (this.request?.token !== token) return;
      const remaining = visibleHomeMixes(mixes, this.hidden);
      this.result = { key, checkedAt: Date.now(), mixes: remaining };
    }).catch(() => {}).finally(() => {
      if (this.request?.token === token) this.request = undefined;
    });
  }

  cancel(): void {
    this.validations.clear();
    this.request = undefined;
    this.result = undefined;
  }

  removeTracks(ids: string[]): void {
    if (!ids.length) return;
    if (this.request) for (const id of ids) this.hidden.add(id);
    if (!this.result) return;
    const removed = new Set(ids);
    this.result = { ...this.result, mixes: visibleHomeMixes(this.result.mixes, removed) };
  }

  async validate(mix: HomeMix, online: boolean): Promise<Track[] | undefined> {
    const key = this.result?.key;
    if (!key || (this.request && this.request.key !== key)) return;
    // A Play Mix check can supersede the check made when the dialog opened.
    const token = Symbol();
    this.validations.set(mix.id, token);
    const ids = new Set(mix.tracks.flatMap((track) => track.youtubeId ? [track.youtubeId] : []));
    let fresh: Track[];
    try {
      fresh = await invoke<Track[]>('home_mix_tracks', { ids: [...ids], online });
      if (this.validations.get(mix.id) !== token) return;
    } finally {
      if (this.validations.get(mix.id) === token) this.validations.delete(mix.id);
    }
    const snapshot = this.result;
    if (snapshot?.key !== key) return;
    const current = snapshot.mixes.find(({ id }) => id === mix.id);
    if (!current) return [];

    const eligible = new Map(fresh.map((track) => [track.youtubeId, track]));
    const retained = current.tracks.flatMap((track) => {
      if (!track.youtubeId || !ids.has(track.youtubeId)) return [track];
      return eligible.get(track.youtubeId) ?? [];
    });
    const mixes = retained.length
      ? snapshot.mixes.map((item) => item === current ? { ...item, tracks: retained } : item)
      : snapshot.mixes.filter((item) => item !== current);
    this.result = { ...snapshot, mixes };
    return retained.filter((track) => track.youtubeId && ids.has(track.youtubeId));
  }
}

export const homeMixes = new HomeMixes();
