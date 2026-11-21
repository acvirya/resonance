<script lang="ts">
  import { library } from '$lib/stores/library.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
</script>

<div class="page-content">
  <PageHeader title="Recents" />
  {#if library.recentTracks.length}<TrackTable tracks={library.recentTracks} />{:else}<EmptyState
      title="No playback history yet"
      description="Play a track from Collections or Explore to start your listening history."
    />{/if}
</div>
