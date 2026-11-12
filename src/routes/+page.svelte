<script lang="ts">
  import { Sparkles, Compass } from 'lucide-svelte';
</script>

<div class="page-content">
  <header>
    <p class="mb-2 text-xs font-medium tracking-widest text-emerald-400 uppercase">
      Your music, everywhere
    </p>
    <h2 class="page-heading">Home</h2>
    <p class="page-description">Ruang untuk menemukan musik yang menemani hari Anda.</p>
  </header>
  <section
    aria-label="Recommendations"
    class="panel flex min-h-64 flex-col items-start justify-center gap-4 bg-linear-to-br from-emerald-950/40 to-zinc-900/30 sm:p-8"
  >
    <span
      class="flex h-12 w-12 items-center justify-center rounded-2xl bg-emerald-400/10 text-emerald-300"
      ><Sparkles class="h-6 w-6" /></span
    >
    <div class="max-w-md">
      <h3 class="text-lg font-semibold">Musik pilihan untuk Anda, segera hadir</h3>
      <p class="page-description">
        Rekomendasi akan hadir di sini. Sambil menunggu, temukan lagu dan artis favorit Anda di
        Explore.
      </p>
    </div>
    <a href="/explore" class="button-primary"><Compass class="h-4 w-4" />Jelajahi musik</a>
  </section>
</div>
