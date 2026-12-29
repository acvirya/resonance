<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { coalescedRefresh } from '$lib/services/coalesced-refresh';
  import { library } from '$lib/stores/library.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  type Usage = {
    cacheBytes: number;
    cacheTracks: number;
    downloadBytes: number;
    downloadTracks: number;
    consistent: boolean;
    undoBytes: number;
    undoLimitBytes: number;
    stagingBytes: number;
    databaseBytes: number;
    assetBytes: number;
    freeBytes: number | null;
    diskBytes: number | null;
    lowDisk: boolean;
    reserveBytes: number;
  };
  let usage = $state<Usage | null>(null);
  let busy = $state(false);
  let retry: ReturnType<typeof setTimeout> | undefined;
  const reader = coalescedRefresh(
    () => invoke<Usage>('storage_usage'),
    (value) => {
      if (value.consistent === false) {
        retry ??= setTimeout(() => {
          retry = undefined;
          void refresh();
        }, 500);
      } else usage = value;
    },
  );
  function size(bytes: number): string {
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    const index = bytes > 0 ? Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024))) : 0;
    return `${(bytes / 1024 ** index).toFixed(index ? 2 : 0)} ${units[index]}`;
  }
  async function refresh() {
    if (!isTauri()) return;
    busy = true;
    try {
      await reader.refresh();
    } catch (error) {
      toasts.show(error);
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    const poll = setInterval(() => void refresh(), 5000);
    return () => {
      reader.dispose();
      clearInterval(poll);
      clearTimeout(retry);
    };
  });
  $effect(() => {
    preferences.cacheStatus;
    library.revision;
    downloads.activeCount;
    undo.entries;
    untrack(() => {
      void refresh();
    });
  });
</script>

<div class="space-y-3" aria-label="Storage usage">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <p class="text-sm font-medium">Storage usage</p>
    <button
      class="button-secondary text-xs"
      aria-label="Refresh usage"
      disabled={busy}
      onclick={() => void refresh()}>{busy ? 'Calculating…' : 'Refresh'}</button
    >
  </div>
  {#if usage}
    <dl class="divide-y divide-zinc-800 text-sm">
      {#each [
        ['Offline downloads', usage.downloadBytes, usage.downloadTracks],
        ['Temporary cache', usage.cacheBytes, usage.cacheTracks],
        ['Undo storage', usage.undoBytes],
        ['Download staging', usage.stagingBytes],
        ['Database and journals', usage.databaseBytes],
        ['Artwork and other assets', Math.max(0, usage.assetBytes - usage.cacheBytes - usage.downloadBytes)],
      ] as [label, bytes, tracks]}
        <div class="flex flex-wrap items-baseline justify-between gap-x-3 py-2">
          <dt class="text-zinc-400">{label}</dt>
          <dd class="tabular-nums">
            {size(Number(bytes))}
            {#if tracks !== undefined}
              <span class="text-xs text-zinc-400">· {tracks} {tracks === 1 ? 'track' : 'tracks'}</span>
            {/if}
          </dd>
        </div>
      {/each}
      <div class="flex flex-wrap justify-between gap-x-3 py-2 font-medium">
        <dt>Available disk space</dt>
        <dd class="tabular-nums">
          {usage.freeBytes === null ? 'Unavailable' : size(usage.freeBytes)}
          {#if usage.diskBytes !== null} / {size(usage.diskBytes)}{/if}
        </dd>
      </div>
    </dl>
  {/if}
  {#if usage?.lowDisk}<p
      role="alert"
      class="rounded-xl border border-amber-900 bg-amber-950/40 p-3 text-sm text-amber-300"
    >
      Disk space is low. New downloads are paused until there is enough room to keep at least 256 MB
      free.
    </p>{/if}
  <details class="text-xs leading-5 text-zinc-400">
    <summary class="cursor-pointer">Undo storage limits</summary>
    <p class="mt-2">
    Undo storage is limited to {size(usage?.undoLimitBytes ?? 1024 ** 3)}, 50 changes, or 24 hours.
    The oldest audio is removed when a limit is reached. Undo still restores Collections, favorites,
    and playlists. Removed audio can be downloaded again. File sizes may change during transfers.
    </p>
  </details>
</div>
