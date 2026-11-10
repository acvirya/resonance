<script lang="ts">
  import { onDestroy } from 'svelte';
  import { FolderOpen, Loader2, Search, X } from 'lucide-svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { player } from '$lib/stores/player.svelte';
  import { library } from '$lib/stores/library.svelte';
  import type { Track } from '$lib/types/music';

  interface ScanProgress {
    count: number;
    current_file: string;
  }

  let isScanning = $state(false);
  let progressCount = $state(0);
  let currentScannedTitle = $state('');
  let scanError = $state<string | null>(null);

  let mounted = true;
  let stopProgress: UnlistenFn | null = null;

  function releaseProgressListener(): void {
    const stop = stopProgress;
    stopProgress = null;
    stop?.();
  }

  onDestroy(() => {
    mounted = false;
    releaseProgressListener();
  });

  async function handleScanFolder(): Promise<void> {
    // Mengunci juga saat dialog native belum ditutup.
    if (isScanning) return;
    isScanning = true;
    scanError = null;
    progressCount = 0;
    currentScannedTitle = 'Memilih folder...';

    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Pilih Folder Musik Anda',
      });

      if (!selected || !mounted) return;

      currentScannedTitle = 'Menyiapkan pemindaian...';

      // Daftarkan listener SEBELUM invoke supaya progress awal tidak terlewat.
      const stop = await listen<ScanProgress>('scan_progress', (event) => {
        if (!mounted) return;
        if (Number.isFinite(event.payload.count)) {
          progressCount = Math.max(0, event.payload.count);
        }
        currentScannedTitle = event.payload.current_file ?? '';
      });

      // Jika navigasi terjadi sewaktu listen() belum selesai, langsung unlisten.
      if (!mounted) {
        stop();
        return;
      }
      stopProgress = stop;

      const tracks = await invoke<Track[]>('scan_music_folder', {
        folderPath: selected,
      });

      // Hanya commit setelah scan SUKSES.
      // Scan ulang satu folder tidak menghapus koleksi folder lainnya.
      library.upsertFolderTracks(selected, tracks);

      // Queue sementara = seluruh library; jangan menggunakan hasil scan
      // folder terakhir saja. Jangan mutasi player.currentTrack secara manual.
      player.setQueue(library.tracks);
    } catch (error) {
      console.error('Gagal memindai folder:', error);
      if (mounted) {
        scanError = error instanceof Error ? error.message : String(error);
      }
    } finally {
      releaseProgressListener();
      if (mounted) {
        isScanning = false;
        currentScannedTitle = '';
      }
    }
  }
</script>

<div class="max-w-6xl space-y-6">
  <header class="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
    <div>
      <h2 class="text-2xl font-bold tracking-tight text-white">All Tracks</h2>
      <p class="mt-1 text-xs text-zinc-400">
        {#if isScanning}
          <span class="font-medium text-emerald-400">
            Memindai: {progressCount} lagu ditemukan
          </span>
          {#if currentScannedTitle}
            <span class="block max-w-sm truncate" title={currentScannedTitle}>
              {currentScannedTitle}
            </span>
          {/if}
        {:else if library.searchQuery.trim()}
          Menampilkan {library.filteredTracks.length} dari {library.tracks.length} lagu
        {:else}
          {library.tracks.length} tracks found in collection
        {/if}
      </p>
    </div>

    <div class="flex items-center gap-3">
      {#if library.tracks.length > 0}
        <div class="relative w-56 sm:w-72">
          <Search
            class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-zinc-400"
          />
          <input
            type="text"
            placeholder="Search title, artist, album..."
            bind:value={library.searchQuery}
            aria-label="Search tracks"
            class="w-full rounded-xl border border-zinc-800 bg-zinc-900/60 py-2 pr-8 pl-9 text-xs text-zinc-100 placeholder-zinc-500 backdrop-blur-md transition-colors outline-none focus:border-emerald-500 focus:bg-zinc-900"
          />
          {#if library.searchQuery}
            <button
              onclick={() => (library.searchQuery = '')}
              aria-label="Clear search"
              title="Clear search"
              class="absolute top-1/2 right-2.5 -translate-y-1/2 text-zinc-400 hover:text-white"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          {/if}
        </div>
      {/if}

      <button
        onclick={() => void handleScanFolder()}
        disabled={isScanning}
        class="flex shrink-0 cursor-pointer items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-sm font-semibold text-zinc-950 shadow-md shadow-emerald-500/20 transition-all hover:bg-emerald-400 active:scale-95 disabled:cursor-not-allowed disabled:opacity-50"
      >
        {#if isScanning}
          <Loader2 class="h-4 w-4 animate-spin" />
          <span>Memindai ({progressCount})...</span>
        {:else}
          <FolderOpen class="h-4 w-4" />
          <span>Scan Folder</span>
        {/if}
      </button>
    </div>
  </header>

  {#if scanError}
    <p
      role="alert"
      class="rounded-lg border border-rose-800/60 bg-rose-950/30 px-3 py-2 text-xs text-rose-300"
    >
      Gagal memindai folder: {scanError}
    </p>
  {/if}

  {#if library.tracks.length === 0 && !isScanning}
    <div
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
    >
      <FolderOpen class="mb-4 h-12 w-12 text-zinc-600" />
      {#if library.scannedFolders.length === 0}
        <h3 class="text-base font-semibold text-white">Belum ada folder yang dipindai</h3>
        <p class="mt-1 max-w-sm text-xs text-zinc-400">
          Klik tombol <strong>Scan Folder</strong> dan pilih folder musik Anda.
        </p>
      {:else}
        <h3 class="text-base font-semibold text-white">Belum ada lagu ditemukan</h3>
        <p class="mt-1 max-w-sm text-xs text-zinc-400">
          {library.scannedFolders.length} folder sudah dipindai, tetapi belum ada track yang ditemukan.
        </p>
      {/if}
    </div>
  {:else if library.filteredTracks.length === 0 && library.searchQuery.trim()}
    <div class="py-16 text-center text-zinc-400">
      <p class="text-sm">Tidak ada lagu yang cocok dengan kata kunci "{library.searchQuery}"</p>
      <button
        onclick={() => (library.searchQuery = '')}
        class="mt-2 cursor-pointer text-xs text-emerald-400 hover:underline"
      >
        Reset pencarian
      </button>
    </div>
  {:else if library.tracks.length > 0}
    <TrackTable tracks={library.filteredTracks} />
  {/if}
</div>
