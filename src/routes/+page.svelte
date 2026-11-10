<script lang="ts">
  import { FolderOpen, Loader2 } from 'lucide-svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { invoke } from '@tauri-apps/api/core';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { player } from '$lib/stores/player.svelte';
  import type { Track } from '$lib/types/music';

  let isScanning = $state(false);
  let scannedTracks = $state<Track[]>([]);

  async function handleScanFolder() {
    try {
      // 1. Munculkan dialog pemilih folder Windows asli
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Pilih Folder Musik Anda',
      });

      if (!selected) return; // Pengguna membatalkan dialog

      isScanning = true;

      // 2. Kirim path folder ke Rust untuk dipindai
      const tracks = await invoke<Track[]>('scan_music_folder', {
        folderPath: selected,
      });

      // 3. Masukkan hasil lagu asli ke state dan antrean player
      scannedTracks = tracks;
      player.queue = tracks;
      if (tracks.length > 0 && !player.currentTrack) {
        player.currentTrack = tracks[0];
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
        {scannedTracks.length} tracks found in collection
      </p>
    </div>

    <!-- Tombol Pemicu Dialog Native -->
    <button
      onclick={handleScanFolder}
      disabled={isScanning}
      class="flex cursor-pointer items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-sm font-semibold text-zinc-950 shadow-md shadow-emerald-500/20 transition-all hover:bg-emerald-400 active:scale-95 disabled:cursor-not-allowed disabled:opacity-50"
    >
      {#if isScanning}
        <Loader2 class="h-4 w-4 animate-spin" />
        <span>Scanning...</span>
      {:else}
        <FolderOpen class="h-4 w-4" />
        <span>Scan Folder</span>
      {/if}
    </button>
  </header>

  <!-- Jika belum ada lagu yang discan, beri pesan petunjuk -->
  {#if scannedTracks.length === 0}
    <div
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
    >
      <FolderOpen class="mb-4 h-12 w-12 text-zinc-600" />
      <h3 class="text-base font-semibold text-white">Belum ada folder yang dipindai</h3>
      <p class="mt-1 max-w-sm text-xs text-zinc-400">
        Klik tombol <strong>Scan Folder</strong> di atas dan pilih folder berisi file musik Anda (MP3,
        FLAC, WAV, dll.).
      </p>
    </div>
  {:else}
    <!-- Tampilkan Tabel Lagu Asli -->
    <TrackTable tracks={scannedTracks} />
  {/if}
</div>
