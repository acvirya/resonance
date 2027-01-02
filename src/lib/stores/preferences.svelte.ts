import { readSaved, save } from '$lib/services/storage';
import { invoke } from '@tauri-apps/api/core';
import type { SortField, SortOrder } from '$lib/services/catalogue-query';
import { normalizeTitleLanguage, trackTitle } from '$lib/services/track-titles';
import type { Track } from '$lib/types/music';
import type { AutomaticDownloadMode } from '$lib/downloads/automatic-download';
import { undo } from './undo.svelte';
import { defaultPrebuffer, isPrebuffer, type Prebuffer } from '$lib/playback/prebuffer';

interface Preferences {
  prebuffer: Prebuffer;
  downloadedSortField: SortField;
  downloadedSortOrder: SortOrder;
  favoriteSortField: SortField;
  favoriteSortOrder: SortOrder;
  sortField: SortField;
  sortOrder: SortOrder;
  titleLanguage: string;
  titleFallbackLanguage: string;
  cacheEnabled: boolean;
  cacheLimit: number;
  cacheGB: number;
  closeBehavior: 'tray' | 'quit';
  automaticDownload: AutomaticDownloadMode;
}
const preferencesKey = 'preferences-v2';
const defaults: Preferences = {
  prebuffer: defaultPrebuffer,
  downloadedSortField: 'added',
  downloadedSortOrder: 'desc',
  favoriteSortField: 'added',
  favoriteSortOrder: 'desc',
  sortField: 'added',
  sortOrder: 'desc',
  titleLanguage: 'original',
  titleFallbackLanguage: 'english',
  cacheEnabled: true,
  cacheLimit: 500,
  cacheGB: 5,
  closeBehavior: 'tray',
  automaticDownload: 'off',
};
export class PreferencesStore {
  cacheStatus = $state<{
    tracks: number;
    bytes: number;
    downloadTracks?: number;
    downloadBytes?: number;
  } | null>(null);
  clearingCache = $state(false);
  private clearPending: Promise<void> | null = null;
  private cacheTail: Promise<unknown> = Promise.resolve();
  refreshCacheStatus(): Promise<void> {
    const result = this.cacheTail
      .catch(() => {})
      .then(async () => {
        this.cacheStatus = await invoke<{ tracks: number; bytes: number }>('audio_cache_status');
      });
    this.cacheTail = result;
    return result;
  }
  clearCache(): Promise<void> {
    if (this.clearPending) return this.clearPending;
    this.clearingCache = true;
    const result = this.cacheTail
      .catch(() => {})
      .then(async () => {
        this.cacheStatus = await invoke<{ tracks: number; bytes: number }>('clear_audio_cache');
      })
      .finally(() => {
        this.clearingCache = false;
        this.clearPending = null;
      });
    this.clearPending = result;
    this.cacheTail = result;
    return result;
  }
  syncCache(
    settings: Pick<Preferences, 'cacheEnabled' | 'cacheLimit' | 'cacheGB'> = this.value,
  ): Promise<unknown> {
    const options = {
      enabled: settings.cacheEnabled,
      limit: settings.cacheLimit,
      maxBytes: Math.round(settings.cacheGB * 1024 ** 3),
    };
    const result = this.cacheTail
      .catch(() => {})
      .then(async () => {
        const status = await invoke<{ tracks: number; bytes: number }>('configure_audio_cache', {
          options,
        });
        this.cacheStatus = status ?? null;
      });
    this.cacheTail = result;
    return result;
  }
  value = $state.raw<Preferences>({ ...defaults });
  restore(): void {
    const isPreferences = (value: unknown): value is Partial<Preferences> =>
      !!value && typeof value === 'object' && !Array.isArray(value);
    const saved = readSaved<Partial<Preferences> | null>(preferencesKey, null, isPreferences)
      ?? readSaved('preferences', {}, isPreferences);
    this.value = {
      ...defaults,
      ...(['added', 'title', 'artist', 'album', 'duration'].includes(saved.downloadedSortField ?? '')
        ? { downloadedSortField: saved.downloadedSortField! }
        : {}),
      ...(saved.downloadedSortOrder === 'asc' ? { downloadedSortOrder: 'asc' as const } : {}),
      ...(['added', 'title', 'artist', 'album', 'duration'].includes(saved.favoriteSortField ?? '')
        ? { favoriteSortField: saved.favoriteSortField! }
        : {}),
      ...(saved.favoriteSortOrder === 'asc' ? { favoriteSortOrder: 'asc' as const } : {}),
      ...(['added', 'title', 'artist', 'album', 'duration'].includes(saved.sortField ?? '')
        ? { sortField: saved.sortField! }
        : {}),
      titleLanguage: savedLanguage(saved.titleLanguage, defaults.titleLanguage),
      titleFallbackLanguage: savedLanguage(
        saved.titleFallbackLanguage,
        defaults.titleFallbackLanguage,
      ),
      ...(saved.sortOrder === 'asc' ? { sortOrder: 'asc' as const } : {}),
      ...(typeof saved.cacheEnabled === 'boolean' ? { cacheEnabled: saved.cacheEnabled } : {}),
      ...(isPrebuffer(saved.prebuffer) ? { prebuffer: saved.prebuffer } : {}),
      ...(saved.closeBehavior === 'quit' ? { closeBehavior: 'quit' as const } : {}),
      ...(saved.automaticDownload === 'favorites' || saved.automaticDownload === 'collections'
        ? { automaticDownload: saved.automaticDownload }
        : {}),
      ...(Number.isSafeInteger(saved.cacheLimit) && saved.cacheLimit! >= 0
        ? { cacheLimit: saved.cacheLimit! }
        : {}),
      ...(typeof saved.cacheGB === 'number' &&
      Number.isFinite(saved.cacheGB) &&
      saved.cacheGB >= 0 &&
      saved.cacheGB <= 1024
        ? { cacheGB: saved.cacheGB }
        : {}),
    };
  }
  displayTitle(track: Track): string {
    return trackTitle(track, this.value.titleLanguage, this.value.titleFallbackLanguage);
  }
  setAutomaticDownload(mode: AutomaticDownloadMode): void {
    const next = { ...this.value, automaticDownload: mode };
    save(preferencesKey, next);
    this.value = next;
  }

  update(changes: Partial<Omit<Preferences, 'automaticDownload'>>): void {
    if (changes.prebuffer !== undefined && !isPrebuffer(changes.prebuffer))
      throw new Error('Invalid prebuffer size.');
    if (
      changes.cacheGB !== undefined &&
      (!Number.isFinite(changes.cacheGB) || changes.cacheGB < 0 || changes.cacheGB > 1024)
    )
      throw new Error('The cache size limit must be between 0 and 1,024 GB.');
    if (
      changes.cacheLimit !== undefined &&
      (!Number.isSafeInteger(changes.cacheLimit) || changes.cacheLimit < 0)
    )
      throw new Error('The cached track limit must be a whole number of 0 or more.');
    const next = {
      ...this.value,
      ...changes,
      titleLanguage: savedLanguage(changes.titleLanguage, this.value.titleLanguage),
      titleFallbackLanguage: savedLanguage(
        changes.titleFallbackLanguage,
        this.value.titleFallbackLanguage,
      ),
    };
    if (JSON.stringify(next) === JSON.stringify(this.value)) return;
    const previous = this.value;
    save(preferencesKey, next);
    this.value = next;
    undo.record('Change settings', () => {
      // Bulk transfer consent only changes from the dedicated Settings control.
      const restored = { ...previous, automaticDownload: this.value.automaticDownload };
      save(preferencesKey, restored);
      this.value = restored;
    });
  }
}
function savedLanguage(value: unknown, fallback: string): string {
  if (typeof value !== 'string' || value.length > 60) return fallback;
  return normalizeTitleLanguage(value) || fallback;
}

export const preferences = new PreferencesStore();
