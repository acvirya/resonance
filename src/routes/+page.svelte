<script lang="ts">
  import { FolderOpen, Loader2, Music2 } from 'lucide-svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { player } from '$lib/stores/player.svelte';
  import type { Track } from '$lib/types/music';

  interface ScanProgress {
    count: number;
    current_file: string;
  }

  let isScanning = $state(false);
  let progressCount = $state(0);
  let currentScannedTitle = $state('');
  let scannedTracks = $state<Track[]>([]);

  async function handleScanFolder() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Pilih Folder Musik Anda',
      });

      if (!selected) return;

      isScanning = true;
      progressCount = 0;
      currentScannedTitle = 'Menyiapkan pemindaian...';

      // Dengarkan event real-time dari Rust di latar belakang
      const unlisten = await listen<ScanProgress>('scan_progress', (event) => {
        progressCount = event.payload.count;
        currentScannedTitle = event.payload.current_file;
      });

      try {
        // Panggil Rust secara asinkron
        const tracks = await invoke<Track[]>('scan_music_folder', {
          folderPath: selected,
        });

        scannedTracks = tracks;
        player.queue = tracks;
        if (tracks.length > 0 && !player.currentTrack) {
          player.currentTrack = tracks[0];
        }
      } finally {
        // Pastikan listener dimatikan setelah selesai agar tidak boros memori
        unlisten();
      }
    } catch (error) {
      console.error('Gagal memindai folder:', error);
    } finally {
      isScanning = false;
    }
  }
</script>

<div class="max-w-6xl space-y-6">
  <!-- Header Banner -->
  <header class="flex items-center justify-between">
    <div>
      <h2 class="text-2xl font-bold tracking-tight text-white">All Tracks</h2>
      <p class="mt-1 text-xs text-zinc-400">
        {#if isScanning}
          <span class="animate-pulse font-medium text-emerald-400">
            Memindai: {progressCount} lagu ditemukan ({currentScannedTitle})
          </span>
        {:else}
          {scannedTracks.length} tracks found in collection
        {/if}
      </p>
    </div>

    <!-- Tombol Scan dengan Real-Time Progress -->
    <button
      onclick={handleScanFolder}
      disabled={isScanning}
      class="flex cursor-pointer items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-sm font-semibold text-zinc-950 shadow-md shadow-emerald-500/20 transition-all hover:bg-emerald-400 active:scale-95 disabled:cursor-not-allowed disabled:opacity-50"
    >
      {#if isScanning}
        <Loader2 class="h-4 w-4 animate-spin" />
        <span>Memindai ({progressCount})...</span>
      {:else}
        <FolderOpen class="h-4 w-4" />
        <span>Scan Folder</span>
      {/if}
    </button>
  </header>

  <!-- Content State -->
  {#if scannedTracks.length === 0 && !isScanning}
    <div
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
    >
      <FolderOpen class="mb-4 h-12 w-12 text-zinc-600" />
      <h3 class="text-base font-semibold text-white">Belum ada folder yang dipindai</h3>
      <p class="mt-1 max-w-sm text-xs text-zinc-400">
        Klik tombol <strong>Scan Folder</strong> di atas dan pilih folder musik Anda.
      </p>
    </div>
  {:else}
    <TrackTable tracks={scannedTracks} />
  {/if}
</div>
