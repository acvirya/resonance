<script lang="ts">
  import { Settings, FolderOpen, Volume2, Info } from 'lucide-svelte';
  import { library } from '$lib/stores/library.svelte';
  import { player } from '$lib/stores/player.svelte';
</script>

<div class="max-w-4xl space-y-8">
  <div>
    <h2 class="text-2xl font-bold tracking-tight text-white">Settings</h2>
    <p class="mt-1 text-xs text-zinc-400">Kelola folder pustaka musik dan preferensi aplikasi</p>
  </div>

  <!-- Section 1: Scanned Folders -->
  <section class="space-y-4 rounded-2xl border border-zinc-800 bg-zinc-900/40 p-6">
    <div class="flex items-center gap-3">
      <FolderOpen class="h-5 w-5 text-emerald-400" />
      <div>
        <h3 class="text-sm font-semibold text-white">Folder Koleksi Musik</h3>
        <p class="text-xs text-zinc-400">
          Daftar folder lokal yang saat ini dipindai oleh Resonance
        </p>
      </div>
    </div>

    {#if library.scannedFolders.length === 0}
      <p class="text-xs text-zinc-500 italic">Belum ada folder yang dipindai.</p>
    {:else}
      <div class="space-y-2">
        {#each library.scannedFolders as folder}
          <div
            class="flex items-center justify-between rounded-xl border border-zinc-800/80 bg-zinc-950/60 px-4 py-3"
          >
            <span class="truncate font-mono text-xs text-zinc-300" title={folder}>{folder}</span>
            <span class="text-[11px] font-medium text-emerald-400">Terpindai</span>
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <!-- Section 2: Audio & App Info -->
  <section class="space-y-4 rounded-2xl border border-zinc-800 bg-zinc-900/40 p-6">
    <div class="flex items-center gap-3">
      <Volume2 class="h-5 w-5 text-emerald-400" />
      <div>
        <h3 class="text-sm font-semibold text-white">Audio Engine</h3>
        <p class="text-xs text-zinc-400">Informasi output native audio Rodio</p>
      </div>
    </div>
    <div class="grid grid-cols-2 gap-4 text-xs">
      <div class="rounded-xl border border-zinc-800/80 bg-zinc-950/60 p-3">
        <span class="text-zinc-500">Output Sink</span>
        <p class="mt-1 font-medium text-zinc-200">Default OS Audio Device</p>
      </div>
      <div class="rounded-xl border border-zinc-800/80 bg-zinc-950/60 p-3">
        <span class="text-zinc-500">Volume Level</span>
        <p class="mt-1 font-medium text-zinc-200">{player.volume}%</p>
      </div>
    </div>
  </section>

  <!-- Section 3: About -->
  <section class="space-y-2 rounded-2xl border border-zinc-800 bg-zinc-900/40 p-6">
    <div class="flex items-center gap-3">
      <Info class="h-5 w-5 text-emerald-400" />
      <h3 class="text-sm font-semibold text-white">About Resonance</h3>
    </div>
    <p class="text-xs text-zinc-400">
      Resonance Music Player v0.1.0 • Built with Tauri v2, Rust, Svelte 5 & Tailwind CSS.
    </p>
  </section>
</div>
