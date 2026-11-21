import type { Track } from './music';

export type MetadataCategory = 'queue' | 'confirmation' | 'extracted';
export type MetadataKey = 'openRouter';

export interface MetadataConfiguration {
  autoExtract: boolean;
  model: string;
  provider: string;
  reasoning: string;
}

export interface MetadataSettings {
  configuration: MetadataConfiguration;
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

export type MetadataReleaseType = 'album' | 'single' | 'ep' | 'compilation';
export type MetadataArtistRole = 'vocal' | 'instrumental' | 'credited';

export interface LocalizedTitle {
  textLanguage: string;
  name: string;
}

export interface MetadataFields {
  titles?: LocalizedTitle[];
  contextDescription?: string | null;
  title: string | null;
  alternativeTitles: string[];
  versionLabel: string | null;
  artists: { name: string; aliases: string[]; role: MetadataArtistRole }[] | null;
  artistGroups: string[] | null;
  album: string | null;
  releaseType?: MetadataReleaseType | null;
  alternativeAlbumTitles: string[];
  releaseYear: number | null;
  isCover: boolean | null;
  isInstrumental: boolean | null;
}

export type MetadataClaimStatus = 'verified' | 'tentative' | 'conflicting' | 'missing';
export type RecordingRelationship =
  'exact_recording' | 'same_work_different_recording' | 'different_work' | 'unknown';

interface MetadataEvidence<T> {
  value: T;
  status: MetadataClaimStatus;
  sources: number[];
}

export interface MetadataClaim extends MetadataEvidence<
  string | number | boolean | { name: string; role: MetadataArtistRole }
> {
  opposingSources?: number[];
  aliases?: MetadataEvidence<string>[];
}

export interface MetadataFieldEvidence {
  status: MetadataClaimStatus;
  partial: boolean;
  claims: MetadataClaim[];
}

export interface MetadataProposal {
  fields: MetadataFields;
  uncertain: boolean;
  evidence: Partial<Record<keyof MetadataFields, number[]>>;
  sources: { id: number; url: string; title: string; text: string }[];
  uncertainFields?: (keyof MetadataFields)[];
  recordingValidated?: boolean;
  videoOnly?: boolean;
  recording?: {
    matched: boolean;
    sources: Record<number, { relationship: RecordingRelationship }>;
  };
  provenance?: Partial<Record<keyof MetadataFields, MetadataFieldEvidence>>;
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
