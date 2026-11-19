<script lang="ts">
  import { library } from '$lib/stores/library.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
</script>

<div class="page-content">
  <PageHeader title="Recents" />
  {#if library.recentTracks.length}<TrackTable tracks={library.recentTracks} />{:else}<EmptyState
      title="Belum ada riwayat pemutaran"
      description="Putar lagu dari Collections atau Explore. Riwayat musik Anda akan tersimpan di sini."
    />{/if}
</div>
