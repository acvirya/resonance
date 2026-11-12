<script lang="ts">
  import { library } from '$lib/stores/library.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import OfflineFilter from '$lib/components/OfflineFilter.svelte';
  let offlineOnly = $state(false);
  const tracks = $derived(
    library.recentTracks.filter((track) => !offlineOnly || library.snapshot(track).downloaded),
  );
</script>

<div class="page-content">
  <header>
    <h2 class="page-heading">Recents</h2>
    <p class="page-description">Dengarkan kembali lagu yang baru Anda putar.</p>
  </header>
  <OfflineFilter bind:value={offlineOnly} />
  {#if tracks.length}<TrackTable {tracks} />{:else}<EmptyState
      title="Belum ada riwayat pemutaran"
      description="Putar lagu dari Collections atau Explore. Riwayat musik Anda akan tersimpan di sini."
    />{/if}
</div>
