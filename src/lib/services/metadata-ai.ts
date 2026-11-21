import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import type {
  MetadataCategory,
  MetadataConfiguration,
  MetadataEdits,
  MetadataJobPage,
  MetadataKey,
  MetadataModel,
  MetadataReasoning,
  MetadataRoute,
  MetadataSettings,
  MetadataUsagePage,
} from '$lib/types/metadata-ai';

export const metadataPageSize = 30;
export const metadataChanged = 'metadata-manager-changed';

type ModelSelection = Pick<MetadataConfiguration, 'model' | 'provider' | 'reasoning'>;
let modelWrites = Promise.resolve();

export const metadataAi = {
  settings: () => modelWrites.then(() => invoke<MetadataSettings>('metadata_settings')),
  setKey: (provider: MetadataKey, value: string | null) =>
    invoke<void>('metadata_set_key', { provider, value }),
  setAuto: (enabled: boolean) => invoke<void>('metadata_set_auto', { enabled }),
  setOverrideYoutubeMusic: (overrideYoutubeMusic: boolean) =>
    invoke<void>('metadata_set_auto', { overrideYoutubeMusic }),
  models: (refresh = false) => invoke<MetadataModel[]>('metadata_models', { refresh }),
  routes: (model: string, refresh = false) =>
    invoke<MetadataRoute[]>('metadata_model_routes', { model, refresh }),
  setModel: ({ model, provider, reasoning }: ModelSelection) => {
    // Route validation is asynchronous. Preserve edit order even when the manager unmounts.
    const result = modelWrites.then(() =>
      invoke<void>('metadata_set_model', { model, provider, reasoning }),
    );
    modelWrites = result.catch(() => {});
    return result;
  },
  jobs: (category: MetadataCategory, search: string, offset: number) =>
    invoke<MetadataJobPage>('metadata_jobs', { category, search, offset }),
  enqueue: (youtubeId: string, replaceEdits: boolean) =>
    invoke<void>('metadata_enqueue', { youtubeId, replaceEdits }),
  removeJob: (youtubeId: string, token: string) =>
    invoke<void>('metadata_remove_job', { youtubeId, token }),
  clearQueue: () => invoke<number>('metadata_clear_queue'),
  dismiss: (youtubeId: string, token: string) =>
    invoke<void>('metadata_dismiss', { youtubeId, token }),
  edit: (youtubeId: string, edits: MetadataEdits) =>
    invoke<Track>('metadata_edit', { youtubeId, edits }),
  reset: (youtubeId: string) => invoke<Track>('metadata_reset', { youtubeId }),
  approve: (youtubeId: string, token: string, replaceEdits: boolean, edits: MetadataEdits) =>
    invoke<Track>('metadata_approve', { youtubeId, token, replaceEdits, edits }),
  approveAll: () => invoke<number>('metadata_approve_all'),
  resume: () => invoke<void>('metadata_resume'),
  usage: (youtubeId: string | null, offset: number) =>
    invoke<MetadataUsagePage>('metadata_usage', { youtubeId, offset }),
};

function effortLabel(value: string): string {
  if (value === 'xhigh') return 'Extra high';
  if (value === 'max') return 'Maximum';
  return value.charAt(0).toUpperCase() + value.slice(1);
}

export function reasoningOptions(reasoning: MetadataReasoning) {
  const defaultValue =
    reasoning.defaultEffort === 'none' || reasoning.defaultEnabled === false
      ? 'Off'
      : reasoning.defaultEffort
        ? effortLabel(reasoning.defaultEffort)
        : reasoning.defaultEnabled
          ? 'On'
          : null;
  return [
    {
      value: 'default',
      label: defaultValue ? `Provider default (${defaultValue})` : 'Provider default',
    },
    ...(reasoning.canDisable ? [{ value: 'off', label: 'Off' }] : []),
    ...reasoning.efforts.map((value) => ({ value, label: effortLabel(value) })),
  ];
}

const dollars = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  maximumFractionDigits: 8,
});

export function metadataPrice(price: number | null | undefined): string {
  return price == null ? '—' : dollars.format(price);
}
