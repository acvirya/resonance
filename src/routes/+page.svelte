<script lang="ts">
  import { FolderOpen, Search } from 'lucide-svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { mockTracks } from '$lib/stores/player.svelte';

  let searchQuery = $state('');
</script>

<div class="max-w-6xl space-y-6">
  <!-- Header Banner -->
  <header class="flex items-center justify-between">
    <div>
      <h1 class="text-xl font-semibold tracking-tight text-zinc-100">Your Library</h1>
      <p class="mt-1 text-xs text-zinc-500">
        {mockTracks.length} tracks in your collection
      </p>
    </div>

    <!-- Search -->
    <div
      class="group flex h-9 w-full items-center gap-2.5 rounded-lg border border-zinc-800/70 bg-zinc-900/60 px-3 transition-all duration-200 focus-within:border-zinc-600 focus-within:bg-zinc-900 sm:w-64"
    >
      <Search
        class="h-4 w-4 shrink-0 text-zinc-500 transition-colors group-focus-within:text-zinc-300"
        strokeWidth={1.8}
      />

      <input
        type="text"
        bind:value={searchQuery}
        placeholder="Search tracks..."
        aria-label="Search tracks"
        class="min-w-0 flex-1 bg-transparent text-xs text-zinc-200 outline-none placeholder:text-zinc-600"
      />
    </div>
  </header>

  <!-- Track Table Component -->
  <TrackTable tracks={mockTracks} />
</div>
