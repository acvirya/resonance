<script lang="ts">
  import { Bookmark, Plus } from 'lucide-svelte';
</script>

<div class="max-w-6xl space-y-6">
  <div class="flex items-center justify-between">
    <div>
      <h2 class="text-2xl font-bold tracking-tight text-white">Playlists</h2>
      <p class="mt-1 text-xs text-zinc-400">Koleksi playlist musik buatan Anda</p>
    </div>
    <button
      class="flex items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-sm font-semibold text-zinc-950 shadow-md shadow-emerald-500/20 transition-colors hover:bg-emerald-400"
    >
      <Plus class="h-4 w-4" />
      <span>New Playlist</span>
    </button>
  </div>

  <div
    class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
  >
    <Bookmark class="mb-3 h-10 w-10 text-zinc-600" />
    <h3 class="text-base font-semibold text-white">Belum ada playlist</h3>
    <p class="mt-1 max-w-sm text-xs text-zinc-400">
      Fitur manajemen playlist lokal akan segera hadir di milestone berikutnya.
    </p>
  </div>
</div>
