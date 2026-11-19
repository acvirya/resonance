<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { online } from '$lib/stores/online.svelte';
  import { downloads } from '$lib/stores/downloads.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import { LoaderCircle, Search } from 'lucide-svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import type { Track } from '$lib/types/music';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  const view = pageMemory.get('/explore');
  $effect(() => pageMemory.save(view));
  async function download(track: Track) {
    try {
      await downloads.start(track);
    } catch (error) {
      toasts.show(error);
    }
  }
</script>

<div class="page-content">
  <PageHeader title="Explore">
    <form
      class="flex items-stretch gap-2"
      onsubmit={(e) => {
        e.preventDefault();
        void online.search(view.search);
      }}
    >
      <SearchField
        bind:value={view.search}
        label="Search online"
        placeholder="Cari lagu atau artis…"
        maxlength={500}
      />
      <button
        type="submit"
        class="button-primary min-h-12 min-w-12 px-0 sm:px-4"
        aria-label="Search"
        aria-busy={online.loading}
        disabled={online.loading || !view.search.trim()}
        >{#if online.loading}<LoaderCircle
            class="h-4 w-4 animate-spin"
            aria-hidden="true"
          />{:else}<Search class="h-4 w-4" aria-hidden="true" />{/if}<span class="hidden sm:inline"
          >Search</span
        ></button
      >
    </form>
    <p role="status" class="sr-only">
      {online.loading ? 'Mencari di YouTube dan YouTube Music…' : ''}
    </p>
  </PageHeader>
  {#if online.results.length}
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
</div>
