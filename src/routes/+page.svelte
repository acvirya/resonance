<script lang="ts">
  import { FolderOpen, Music } from 'lucide-svelte';
</script>

<div class="max-w-5xl space-y-8">
  <!-- Empty State Placeholder (Sebelum kita sambungkan ke Rust) -->
  <div
    class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
  >
    <div
      class="mb-4 flex h-14 w-14 items-center justify-center rounded-2xl bg-zinc-800/80 text-zinc-400"
    >
      <Music class="h-7 w-7" />
    </div>
    <h3 class="text-base font-semibold text-white">Belum ada lagu yang dimuat</h3>
    <p class="mt-1 max-w-sm text-xs text-zinc-400">
      Di langkah berikutnya, kita akan menghubungkan tombol scan ini ke backend Rust untuk membaca
      file audio asli dari komputer Anda!
    </p>
  </div>
</div>
