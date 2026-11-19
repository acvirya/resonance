<script lang="ts">
  import { library } from '$lib/stores/library.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import OfflineFilter from '$lib/components/OfflineFilter.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  const view = pageMemory.get('/recent');
  $effect(() => pageMemory.save(view));
  const tracks = $derived(
    library.recentTracks.filter((track) => !view.offlineOnly || library.snapshot(track).downloaded),
  );
</script>

<div class="page-content">
  <PageHeader title="Recents" />
  <OfflineFilter bind:value={view.offlineOnly} />
  {#if tracks.length}<TrackTable {tracks} />{:else}<EmptyState
      title="Belum ada riwayat pemutaran"
      description="Putar lagu dari Collections atau Explore. Riwayat musik Anda akan tersimpan di sini."
    />{/if}
</div>
