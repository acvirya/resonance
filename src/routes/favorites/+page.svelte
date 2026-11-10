<script lang="ts">
  import { Heart, Search, X } from 'lucide-svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import { library } from '$lib/stores/library.svelte';

  let localSearch = $state('');

  let displayedFavorites = $derived.by(() => {
    const query = localSearch.trim().toLocaleLowerCase('id');
    const favorites = library.favoriteTracks;
    if (!query) return favorites;

    return favorites.filter((track) =>
      [track.title, track.artist, track.album].some((val) =>
        (val ?? '').toLocaleLowerCase('id').includes(query),
      ),
    );
  });
</script>

<div class="max-w-6xl space-y-6">
  <!-- Header Favorites -->
  <header class="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
    <div>
      <div class="flex items-center gap-2.5">
        <div
          class="flex h-8 w-8 items-center justify-center rounded-lg bg-emerald-500/10 text-emerald-400"
        >
          <Heart class="h-4.5 w-4.5 fill-current" />
        </div>
        <h2 class="text-2xl font-bold tracking-tight text-white">Favorites</h2>
      </div>
      <p class="mt-1 text-xs text-zinc-400">
        {#if localSearch.trim()}
          Menampilkan {displayedFavorites.length} dari {library.favoriteTracks.length} lagu favorit
        {:else}
          {library.favoriteTracks.length} lagu favorit tersimpan
        {/if}
      </p>
    </div>

    {#if library.favoriteTracks.length > 0}
      <div class="relative w-56 sm:w-72">
        <Search
          class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-zinc-400"
        />
        <input
          type="text"
          placeholder="Cari lagu favorit..."
          bind:value={localSearch}
          aria-label="Cari favorit"
          class="w-full rounded-xl border border-zinc-800 bg-zinc-900/60 py-2 pr-8 pl-9 text-xs text-zinc-100 placeholder-zinc-500 backdrop-blur-md transition-colors outline-none focus:border-emerald-500 focus:bg-zinc-900"
        />
        {#if localSearch}
          <button
            onclick={() => (localSearch = '')}
            aria-label="Clear search"
            class="absolute top-1/2 right-2.5 -translate-y-1/2 text-zinc-400 hover:text-white"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        {/if}
      </div>
    {/if}
  </header>

  <!-- Content -->
  {#if library.favoriteTracks.length === 0}
    <div
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-zinc-800 bg-zinc-900/20 py-20 text-center"
    >
      <Heart class="mb-3 h-10 w-10 text-zinc-600" />
      <h3 class="text-base font-semibold text-white">Belum ada lagu favorit</h3>
      <p class="mt-1 max-w-sm text-xs text-zinc-400">
        Tandai lagu favorit Anda dengan mengklik ikon hati di baris lagu atau player bar di bawah.
      </p>
    </div>
  {:else if displayedFavorites.length === 0 && localSearch.trim()}
    <div class="py-16 text-center text-zinc-400">
      <p class="text-sm">Tidak ada lagu favorit yang cocok dengan kata kunci "{localSearch}"</p>
      <button
        onclick={() => (localSearch = '')}
        class="mt-2 cursor-pointer text-xs text-emerald-400 hover:underline"
      >
        Reset pencarian
      </button>
    </div>
  {:else}
    <TrackTable tracks={displayedFavorites} />
  {/if}
</div>
