<script lang="ts">
  import { library } from '$lib/stores/library.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
</script>

<div class="page-content">
  <header>
    <h2 class="page-heading">Recent Tracks</h2>
    <p class="page-description">Dengarkan kembali lagu yang baru Anda putar.</p>
  </header>
  {#if library.recentTracks.length}<TrackTable tracks={library.recentTracks} />{:else}<EmptyState
      title="Belum ada riwayat pemutaran"
      description="Putar lagu dari Library atau Explore. Riwayat musik Anda akan tersimpan di sini."
    />{/if}
</div>
