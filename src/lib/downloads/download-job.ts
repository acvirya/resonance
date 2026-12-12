import type { Track } from '$lib/types/music';

export interface DownloadProgress {
  jobId: string;
  percent: number | null;
  stage: string;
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
}
