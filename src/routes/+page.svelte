<script lang="ts">
  import { Sparkles, Compass } from 'lucide-svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
</script>

<div class="page-content">
  <PageHeader title="Home" />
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
