import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import type {
  MetadataCategory,
  MetadataConfiguration,
  MetadataEdits,
  MetadataJob,
  MetadataKey,
  MetadataModel,
  MetadataPage,
  MetadataSettings,
  MetadataUsagePage,
} from '$lib/types/metadata-ai';

export const metadataPageSize = 30;
export const metadataChanged = 'metadata-manager-changed';

export const metadataAi = {
  settings: () => invoke<MetadataSettings>('metadata_settings'),
  setKey: (provider: MetadataKey, value: string | null) =>
    invoke<void>('metadata_set_key', { provider, value }),
  setAuto: (enabled: boolean) => invoke<void>('metadata_set_auto', { enabled }),
  models: () => invoke<MetadataModel[]>('metadata_models'),
  setModel: ({ model, provider, reasoning }: MetadataConfiguration) =>
    invoke<void>('metadata_set_model', { model, provider, reasoning }),
  jobs: (category: MetadataCategory, search: string, offset: number) =>
    invoke<MetadataPage<MetadataJob>>('metadata_jobs', { category, search, offset }),
  enqueue: (youtubeId: string, replaceEdits: boolean) =>
    invoke<void>('metadata_enqueue', { youtubeId, replaceEdits }),
  dismiss: (youtubeId: string, token: string) =>
    invoke<void>('metadata_dismiss', { youtubeId, token }),
  edit: (youtubeId: string, edits: MetadataEdits) =>
    invoke<Track>('metadata_edit', { youtubeId, edits }),
  approve: (youtubeId: string, token: string, replaceEdits: boolean, edits: MetadataEdits) =>
    invoke<Track>('metadata_approve', { youtubeId, token, replaceEdits, edits }),
  resume: () => invoke<void>('metadata_resume'),
  usage: (youtubeId: string | null, offset: number) =>
    invoke<MetadataUsagePage>('metadata_usage', { youtubeId, offset }),
};

export function reasoningOptions(model: string, provider: string, supported: boolean) {
  const options = [{ value: 'default', label: 'Provider default' }];
  if (!supported) return options;
  if (model !== 'openai/gpt-oss-20b' && provider !== 'relace/fp4')
    options.push({ value: 'off', label: 'Off' });
  for (const effort of model === 'openai/gpt-oss-20b'
    ? ['low', 'medium', 'high']
    : ['minimal', 'low', 'medium', 'high']) {
    options.push({ value: effort, label: effort[0].toUpperCase() + effort.slice(1) });
  }
  return options;
}

const dollars = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  maximumFractionDigits: 8,
});

export function metadataPrice(price: number | null | undefined): string {
  return price == null ? '—' : dollars.format(price);
}
