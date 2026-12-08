import { invoke, isTauri } from '@tauri-apps/api/core';

export type ExtractionSchedule =
  | { kind: 'hourly' }
  | { kind: 'interval'; minutes: number }
  | { kind: 'daily'; hour: number; minute: number }
  | { kind: 'ready'; count: number };

export type RecommendationSettings = {
  offlineEnabled: boolean;
  rankingVersion: 'v1' | 'v2';
  extractionEnabled: boolean;
  preferGpu: boolean;
  arousalBelow: number;
  arousalAbove: number;
  schedule: ExtractionSchedule;
  concurrentChunks: number;
  cpuThreads: number;
  minimumBattery: number;
  maximumTemperature: number;
  thermalCooldownSeconds: number;
  maxInferenceSeconds: number;
  inferenceCooldownSeconds: number;
};

class RecommendationPreferences {
  value = $state.raw<RecommendationSettings | null>(null);
  platform = $state('');
  private pending: Promise<void> | null = null;
  private listeners = new Set<(value: RecommendationSettings) => void>();

  get desktopExtractor(): boolean {
    return ['windows', 'linux'].includes(this.platform);
  }

  connect(listener: (settings: RecommendationSettings) => void): () => void {
    this.listeners.add(listener);
    if (this.value) listener(this.value);
    return () => this.listeners.delete(listener);
  }

  load(): Promise<void> {
    if (!isTauri() || this.value) return Promise.resolve();
    return this.pending ??= Promise.all([
      invoke<RecommendationSettings>('recommendation_settings'),
      invoke<string>('app_platform'),
    ]).then(([value, platform]) => {
      this.platform = platform;
      this.setValue(value);
    }).finally(() => { this.pending = null; });
  }

  async save(value: RecommendationSettings): Promise<void> {
    this.setValue(await invoke<RecommendationSettings>('recommendation_set_settings', { value }));
  }

  private setValue(value: RecommendationSettings): void {
    this.value = value;
    for (const listener of this.listeners) listener(value);
  }
}

export const recommendationPreferences = new RecommendationPreferences();

export function rememberAnalysisInteraction(ids: (string | undefined)[]): void {
  if (!recommendationPreferences.desktopExtractor) return;
  const unique = [...new Set(ids.filter((id): id is string => Boolean(id)))];
  void (async () => {
    for (let offset = 0; offset < unique.length; offset += 500) {
      await invoke('recommendation_interaction', { ids: unique.slice(offset, offset + 500) });
    }
  })().catch(() => {});
}
