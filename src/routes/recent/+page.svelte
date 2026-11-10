<script lang="ts">
  import { History } from 'lucide-svelte';
</script>

<div class="max-w-6xl space-y-6">
  <div>
    <h2 class="text-2xl font-bold tracking-tight text-white">Recent Tracks</h2>
    <p class="mt-1 text-xs text-zinc-400">Riwayat lagu yang baru saja diputar</p>
  </div>

  <div
    class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
  >
    <History class="mb-3 h-10 w-10 text-zinc-600" />
    <h3 class="text-base font-semibold text-white">Riwayat Pemutaran</h3>
    <p class="mt-1 max-w-sm text-xs text-zinc-400">
      Riwayat lagu yang selesai Anda putar akan tercatat di sini.
    </p>
  </div>
</div>
