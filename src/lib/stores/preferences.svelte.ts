import { readSaved, save } from '$lib/services/storage';
import { invoke } from '@tauri-apps/api/core';
import type { SortField, SortOrder } from '$lib/services/catalogue-query';
import { undo } from './undo.svelte';

interface Preferences {
  sortField: SortField;
  sortOrder: SortOrder;
  cacheEnabled: boolean;
  cacheLimit: number;
  cacheGB: number;
  closeBehavior: 'tray' | 'quit';
}
const defaults: Preferences = {
  sortField: 'title',
  sortOrder: 'asc',
  cacheEnabled: true,
  cacheLimit: 500,
  cacheGB: 5,
  closeBehavior: 'tray',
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
        await undo.refresh();
      })
      .finally(() => {
        this.clearingCache = false;
        this.clearPending = null;
      });
    this.clearPending = result;
    this.cacheTail = result;
    return result;
  }
  syncCache(): Promise<unknown> {
    const options = {
      enabled: this.value.cacheEnabled,
      limit: this.value.cacheLimit,
      maxBytes: Math.round(this.value.cacheGB * 1024 ** 3),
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
    const saved = readSaved<Partial<Preferences>>(
      'preferences',
      {},
      (v): v is Partial<Preferences> => !!v && typeof v === 'object',
    );
    this.value = {
      ...defaults,
      ...(['title', 'artist', 'album', 'duration'].includes(saved.sortField ?? '')
        ? { sortField: saved.sortField! }
        : {}),
      ...(saved.sortOrder === 'desc' ? { sortOrder: 'desc' as const } : {}),
      ...(typeof saved.cacheEnabled === 'boolean' ? { cacheEnabled: saved.cacheEnabled } : {}),
      ...(saved.closeBehavior === 'quit' ? { closeBehavior: 'quit' as const } : {}),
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
  update(changes: Partial<Preferences>): void {
    if (
      changes.cacheGB !== undefined &&
      (!Number.isFinite(changes.cacheGB) || changes.cacheGB < 0 || changes.cacheGB > 1024)
    )
      throw new Error('Batas cache harus antara 0 dan 1024 GB.');
    if (
      changes.cacheLimit !== undefined &&
      (!Number.isSafeInteger(changes.cacheLimit) || changes.cacheLimit < 0)
    )
      throw new Error('Batas cache harus berupa bilangan bulat minimal 0.');
    const next = { ...this.value, ...changes };
    if (JSON.stringify(next) === JSON.stringify(this.value)) return;
    const previous = this.value;
    undo.record('Change settings', () => {
      save('preferences', previous);
      this.value = previous;
    });
    save('preferences', next);
    this.value = next;
  }
}
export const preferences = new PreferencesStore();
