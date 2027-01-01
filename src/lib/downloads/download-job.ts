import type { Track } from '$lib/types/music';

export const FORBIDDEN_COOLDOWN_MS = 60_000;
export const MAX_FORBIDDEN_RETRIES = 3;

export interface DownloadProgress {
  jobId: string;
  percent: number | null;
  stage: string;
  provider?: 'yt-dlp' | 'newpipe';
}
export interface DownloadJob extends DownloadProgress {
  automatic?: true;
  storageBlocked?: true;
  undoGroupId?: string;
  cancelledByChange?: { id: string; at: number };
  title: string;
  track: Track;
  error?: string;
  filePath?: string;
  networkRetries?: number;
  retryAt?: number;
  forbiddenRetries?: number;
  forbiddenUntil?: number;
  excludedProvider?: DownloadProgress['provider'];
}
