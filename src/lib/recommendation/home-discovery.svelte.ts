import { invoke } from '@tauri-apps/api/core';
import { recordError } from '$lib/services/error-log';
import { isPlayable } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';
import type { Track } from '$lib/types/music';

const MAX_SEEDS = 10;

export class HomeDiscovery {
  tracks = $state.raw<Track[]>([]);
  pending = $state(false);
  error = $state<'history' | 'radio' | null>(null);
  private seeds = $state.raw<string[] | null>(null);
  private completed = $state(0);
  private seen = new Set<string>();

  get hasMore(): boolean {
    return this.completed < (this.seeds?.length ?? 0);
  }

  connect(): () => void {
    const resumeFirstBatch = () => {
      if (this.completed === 0 && this.hasMore) void this.loadMore(false);
    };
    void this.start();
    return connectivity.subscribe(resumeFirstBatch);
  }

  async refreshEmptyHistory(): Promise<void> {
    // Startup owns the first lookup. Keep an established discovery session stable.
    if (this.seeds?.length === 0 && !this.error) await this.start();
  }

  async start(): Promise<void> {
    if (this.pending || this.seeds?.length) return;
    this.pending = true;
    this.error = null;
    try {
      const seeds = [...new Set(await invoke<string[]>('home_discovery_seeds'))].slice(0, MAX_SEEDS);
      for (let index = seeds.length - 1; index > 0; index--) {
        const other = Math.floor(Math.random() * (index + 1));
        [seeds[index], seeds[other]] = [seeds[other], seeds[index]];
      }
      this.seeds = seeds;
    } catch (error) {
      this.error = 'history';
      recordError('Home discovery history', error);
    } finally {
      this.pending = false;
    }
    await this.loadMore(false);
  }

  async loadMore(interactive = true): Promise<void> {
    const seeds = this.seeds;
    if (!seeds) return;
    const youtubeId = seeds[this.completed];
    if (!youtubeId || this.pending || !connectivity.online) return;
    this.pending = true;
    this.error = null;
    try {
      const request = () => invoke<{ tracks: Track[] }>('online_radio', { youtubeId, continuation: null, interactive });
      const { tracks } = await (interactive ? request() : connectivity.automatic(request, () => seeds === this.seeds));
      const additions = tracks.filter((track) => {
        const id = track.youtubeId;
        if (!id || !isPlayable(track) || track.inLibrary || this.seen.has(id)) return false;
        this.seen.add(id);
        return true;
      });
      if (additions.length) this.tracks = [...this.tracks, ...additions];
      this.completed++;
    } catch (error) {
      // Give other seeds a turn, and keep this one available for another attempt.
      this.seeds = [...seeds.toSpliced(this.completed, 1), youtubeId];
      this.error = 'radio';
      recordError('Home discovery radio', error, youtubeId);
    } finally {
      this.pending = false;
    }
  }
}

export const homeDiscovery = new HomeDiscovery();
