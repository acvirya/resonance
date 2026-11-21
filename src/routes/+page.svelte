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
      <h3 class="text-lg font-semibold">Personalized recommendations are coming</h3>
      <p class="page-description">In the meantime, find tracks and artists you love in Explore.</p>
    </div>
    <a href="/explore" class="button-primary"><Compass class="h-4 w-4" />Explore music</a>
  </section>
</div>
