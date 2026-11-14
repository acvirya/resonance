<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  type Usage = {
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
  let revision = $state(0);
  let active = true;
  function size(bytes: number): string {
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    const index = bytes > 0 ? Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024))) : 0;
    return `${(bytes / 1024 ** index).toFixed(index ? 2 : 0)} ${units[index]}`;
  }
  async function refresh() {
    if (busy || !isTauri()) return;
    busy = true;
    try {
      const value = await invoke<Usage>('storage_usage');
      if (active) usage = value;
    } catch (error) {
      toasts.show(error);
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void refresh();
    return () => {
      active = false;
    };
  });
  $effect(() => {
    // Cache clearing changes this snapshot; measurement stays off the startup path.
    preferences.cacheStatus;
    revision;
    untrack(() => {
      void refresh();
    });
  });
</script>

<div class="space-y-3" aria-label="Storage usage">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <p class="text-sm font-medium">Pemakaian penyimpanan</p>
    <button
      class="button-secondary text-xs"
      aria-label="Refresh usage"
      disabled={busy}
      onclick={() => {
        revision++;
        void preferences.refreshCacheStatus().catch((e) => toasts.show(e));
      }}>{busy ? 'Menghitung...' : 'Perbarui'}</button
    >
  </div>
  <div class="grid min-w-0 gap-3 sm:grid-cols-2">
    {#if preferences.cacheStatus}
      <div class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-4">
        <p class="text-xs text-zinc-500">Cache sementara</p>
        <p class="mt-1 text-sm">
          {size(preferences.cacheStatus.bytes)} &middot; {preferences.cacheStatus.tracks} lagu
        </p>
      </div>
      <div class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-4">
        <p class="text-xs text-zinc-500">Download offline</p>
        <p class="mt-1 text-sm">
          {size(preferences.cacheStatus.downloadBytes ?? 0)} &middot; {preferences.cacheStatus
            .downloadTracks ?? 0} lagu
        </p>
      </div>
    {/if}
    {#if usage}
      {#each [['Penampungan Undo', usage.undoBytes], ['Staging download', usage.stagingBytes], ['Database dan jurnal', usage.databaseBytes], ['Cover, manifest, dan aset lain', Math.max(0, usage.assetBytes - (preferences.cacheStatus?.bytes ?? 0) - (preferences.cacheStatus?.downloadBytes ?? 0))]] as [label, bytes]}
        <div class="min-w-0 rounded-xl border border-zinc-800 bg-zinc-950/60 p-4">
          <p class="text-xs text-zinc-500">{label}</p>
          <p class="mt-1 text-sm">{size(Number(bytes))}</p>
        </div>
      {/each}
      <div class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-4 sm:col-span-2">
        <p class="text-xs text-zinc-500">Ruang disk tersedia</p>
        <p class="mt-1 text-sm">
          {usage.freeBytes === null ? 'Tidak tersedia' : size(usage.freeBytes)}{usage.diskBytes ===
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
      Ruang disk hampir penuh. Download baru dihentikan sampai tersedia ruang dengan cadangan
      minimum 256 MB.
    </p>{/if}
  <p class="text-xs leading-relaxed text-zinc-500">
    Audio untuk Undo disimpan maksimal {size(usage?.undoLimitBytes ?? 1024 ** 3)}, 50 perubahan,
    atau 24 jam. Audio tertua dilepas saat batas tercapai. Undo tetap memulihkan Collections,
    favorit, dan playlist; audio yang sudah dilepas perlu didownload ulang. Angka merupakan ukuran
    file saat pengukuran dan dapat berubah selama transfer.
  </p>
</div>
