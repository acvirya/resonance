import type { Track } from './music';

export type MetadataCategory = 'queue' | 'confirmation' | 'extracted';
export type MetadataKey = 'tavily' | 'openRouter';

export interface MetadataConfiguration {
  autoExtract: boolean;
  model: string;
  provider: string;
  reasoning: string;
}

export interface MetadataSettings {
  configuration: MetadataConfiguration;
  tavilyKeySaved: boolean;
  openRouterKeySaved: boolean;
  credentialError: string | null;
  paused: string | null;
  retryAt: number | null;
}

export interface MetadataProvider {
  id: string;
  name: string;
  supportsReasoning: boolean;
  promptPrice: number | null;
  completionPrice: number | null;
  cacheReadPrice: number | null;
  cacheWritePrice: number | null;
}

export interface MetadataModel {
  id: string;
  name: string;
  providers: MetadataProvider[];
}

export interface MetadataFields {
  title: string | null;
  alternativeTitles: string[];
  versionLabel: string | null;
  artists:
    { name: string; aliases: string[]; role: 'vocal' | 'instrumental' | 'credited' }[] | null;
  artistGroups: string[] | null;
  album: string | null;
  alternativeAlbumTitles: string[];
  releaseYear: number | null;
  isCover: boolean | null;
  isInstrumental: boolean | null;
}

export interface MetadataProposal {
  fields: MetadataFields;
  uncertain: boolean;
  evidence: Partial<Record<keyof MetadataFields, number[]>>;
  sources: { id: number; url: string; title: string; text: string }[];
  uncertainFields?: (keyof MetadataFields)[];
  recordingValidated?: boolean;
}

export type MetadataEdits = Partial<MetadataFields>;

export interface TrackMetadata {
  source: { title: string; artist: string | null; album: string | null };
  manual: { title: boolean; artist: boolean; album: boolean };
  overrides?: MetadataEdits;
  ai: { extractionId: string; proposal: MetadataProposal } | null;
}

export interface MetadataJob {
  track: Track;
  token: string | null;
  status: 'queued' | 'running' | 'failed' | 'ready' | 'extracted';
  replaceEdits: boolean;
  error: string | null;
  proposal: MetadataProposal | null;
}

export interface MetadataPage<T> {
  items: T[];
  total: number;
}

export interface MetadataUsage {
  promptTokens: number;
  completionTokens: number;
  cachedTokens: number;
  cost: number | null;
  tavilyCredits: number;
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
