<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { online } from '$lib/stores/online.svelte';
  import { downloads } from '$lib/stores/downloads.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import { Search } from 'lucide-svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import type { Track } from '$lib/types/music';
  let query = $state('');
  async function download(track: Track) {
    try {
      await downloads.start(track);
    } catch (error) {
      toasts.show(error);
    }
  }
</script>

<div class="page-content">
  <header>
    <p class="mb-2 text-xs font-medium tracking-widest text-emerald-400 uppercase">
      Discover something new
    </p>
    <h2 class="page-heading">Explore</h2>
    <p class="page-description">
      Temukan musik dari YouTube dan YouTube Music. Cari, dengarkan, dan simpan lagu favorit Anda.
    </p>
  </header>
  <form
    class="flex flex-col gap-3 sm:flex-row"
    onsubmit={(e) => {
      e.preventDefault();
      void online.search(query);
    }}
  >
    <SearchField
      bind:value={query}
      label="Search online"
      placeholder="Cari lagu atau artis…"
      maxlength={500}
    />
    <button class="button-primary min-h-12" disabled={online.loading || !query.trim()}
      ><Search class="h-4 w-4" />{online.loading ? 'Searching...' : 'Search'}</button
    >
  </form>
  {#if online.loading}<p role="status" class="text-sm text-emerald-400">
      Mencari di YouTube dan YouTube Music…
    </p>{/if}
  {#if online.results.length}
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h3 class="text-sm font-medium text-zinc-400">{online.results.length} hasil pencarian</h3>
    </div>
    <TrackTable
      tracks={online.results}
      resetKey={online.resultVersion}
      onDownload={(track) => void download(track)}
    />
  {:else if online.searched && !online.loading && !online.error}
    <EmptyState
      title="Tidak ada hasil ditemukan"
      description="Coba judul lagu, artis, atau kata kunci yang berbeda."
    />
  {:else if !online.searched}
    <EmptyState
      title="Musik berikutnya menanti Anda"
      description="Satu pencarian untuk dua katalog. Mulai dengan nama artis atau lagu yang ingin Anda dengar."
    />
  {/if}
  {#if downloads.jobs.length}
    <a href="/downloads" aria-label="Downloads" class="button-secondary self-start"
      >Downloads ? {downloads.activeCount} active ? {downloads.jobs.filter(
        (job) => job.stage === 'completed',
      ).length} completed</a
    >
  {/if}
</div>
