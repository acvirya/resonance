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
  <div class="grid min-w-0 gap-3 sm:grid-cols-2">
    {#if usage}
      <div class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-4">
        <p class="text-xs text-zinc-500">Temporary cache</p>
        <p class="mt-1 text-sm">
          {size(usage.cacheBytes)} &middot; {usage.cacheTracks}
          {usage.cacheTracks === 1 ? 'track' : 'tracks'}
        </p>
      </div>
      <div class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-4">
        <p class="text-xs text-zinc-500">Offline downloads</p>
        <p class="mt-1 text-sm">
          {size(usage.downloadBytes)} &middot; {usage.downloadTracks}
          {usage.downloadTracks === 1 ? 'track' : 'tracks'}
        </p>
      </div>
    {/if}
    {#if usage}
      {#each [['Undo storage', usage.undoBytes], ['Download staging', usage.stagingBytes], ['Database and journals', usage.databaseBytes], ['Artwork, manifests, and other assets', Math.max(0, usage.assetBytes - usage.cacheBytes - usage.downloadBytes)]] as [label, bytes]}
        <div class="min-w-0 rounded-xl border border-zinc-800 bg-zinc-950/60 p-4">
          <p class="text-xs text-zinc-500">{label}</p>
          <p class="mt-1 text-sm">{size(Number(bytes))}</p>
        </div>
      {/each}
      <div class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-4 sm:col-span-2">
        <p class="text-xs text-zinc-500">Available disk space</p>
        <p class="mt-1 text-sm">
          {usage.freeBytes === null ? 'Unavailable' : size(usage.freeBytes)}{usage.diskBytes ===
          null
            ? ''
            : ` / ${size(usage.diskBytes)}`}
        </p>
      </div>
    {/if}
  </div>
  {#if usage?.lowDisk}<p
      role="alert"
      class="rounded-xl border border-amber-900 bg-amber-950/40 p-3 text-sm text-amber-300"
    >
      Disk space is low. New downloads are paused until there is enough room to keep at least 256 MB
      free.
    </p>{/if}
  <p class="text-xs leading-relaxed text-zinc-500">
    Undo storage is limited to {size(usage?.undoLimitBytes ?? 1024 ** 3)}, 50 changes, or 24 hours.
    The oldest audio is removed when a limit is reached. Undo still restores Collections, favorites,
    and playlists. Removed audio can be downloaded again. File sizes may change during transfers.
  </p>
</div>
