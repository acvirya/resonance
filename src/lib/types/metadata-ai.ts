import type { Track } from './music';

export type MetadataCategory = 'queue' | 'confirmation' | 'extracted';
export type MetadataService = 'openrouter' | 'openai';
export type MetadataKey = 'openRouter' | 'openAi';
export type OpenAiAuth = 'apiKey' | 'chatGpt';

export interface MetadataConfiguration {
  autoExtract: boolean;
  overrideYoutubeMusic: boolean;
  autoConfirm: boolean;
  service: MetadataService;
  openAiAuth: OpenAiAuth;
  model: string;
  provider: string;
  reasoning: string;
}

export interface MetadataSettings {
  configuration: MetadataConfiguration;
  openRouterKeySaved: boolean;
  openAiKeySaved: boolean;
  chatGpt: { connected: boolean; email: string | null };
  credentialError: string | null;
  paused: string | null;
  retryAt: number | null;
}

export interface MetadataReasoning {
  efforts: string[];
  defaultEffort: string | null;
  defaultEnabled: boolean | null;
  mandatory: boolean;
  canDisable: boolean;
  maxBudget: number | null;
}

export interface MetadataPrices {
  promptPrice: number | null;
  completionPrice: number | null;
  cacheReadPrice: number | null;
  cacheWritePrice: number | null;
}

export interface MetadataRoute {
  id: string;
  name: string;
  prices: MetadataPrices;
  maxCompletionTokens: number | null;
  reasoning: MetadataReasoning;
}

export interface MetadataModel {
  id: string;
  name: string;
  batch: boolean;
}

export interface LocalizedTitle {
  textLanguage: string;
  name: string;
}

export interface MetadataFields {
  titles?: LocalizedTitle[];
  artists?: string[];
  contextDescription?: string | null;
}

export interface MetadataProposal {
  fields: MetadataFields;
}

export type MetadataEdits = MetadataFields & { album?: string | null };

export interface TrackMetadata extends MetadataFields {
  source: { title: string; artist: string | null; album?: string | null };
  manual: { titles: boolean; artists: boolean; contextDescription: boolean; album?: boolean };
  extractionId?: string;
}

export interface MetadataJob {
  track: Track;
  hasLocalCover?: boolean;
  editState: 'new' | 'youtube' | 'ai' | 'user';
  token: string | null;
  status: 'queued' | 'running' | 'submitted' | 'failed' | 'ready' | 'extracted';
  replaceEdits: boolean;
  error: string | null;
  proposal: MetadataProposal | null;
}

export interface MetadataPage<T> {
  items: T[];
  total: number;
}

export interface MetadataJobPage extends MetadataPage<MetadataJob> {
  actionable: number;
  failed: number;
}

export interface MetadataUsage {
  promptTokens: number;
  completionTokens: number;
  cachedTokens: number;
  cost: number | null;
}

export interface MetadataUsageRow extends MetadataUsage {
  id: number;
  youtubeId: string;
  title: string;
  model: string;
  provider: string;
  created: number;
  status: string;
}

export interface MetadataUsagePage extends MetadataPage<MetadataUsageRow> {
  totals: MetadataUsage;
}
