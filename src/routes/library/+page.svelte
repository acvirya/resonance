<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { ChevronRight } from 'lucide-svelte';
  import { libraryNavigation } from '$lib/navigation';
  import { library } from '$lib/stores/library.svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import CollectionPage from '$lib/components/CollectionPage.svelte';
  import PlaylistCover from '$lib/components/PlaylistCover.svelte';

  const view = pageMemory.get('/library:search');
  const query = $derived(view.search.trim().toLocaleLowerCase());
  const matches = $derived(
    playlists.items.filter((item) => item.name.toLocaleLowerCase().includes(query)),
  );
  let counts = $state<number[]>();
  $effect(() => {
    library.revision;
    if (!library.ready || query) return;
    let active = true;
    void invoke<number[]>('library_counts')
      .then((value) => {
        if (active) counts = value;
      })
      .catch(() => {
        if (active) counts = undefined;
      });
    return () => {
      active = false;
    };
  });

  function total(count: number | undefined, noun = 'track') {
    return count === undefined
      ? ''
      : count.toLocaleString() + ' ' + noun + (count === 1 ? '' : 's');
  }
  const summaries = $derived<Record<string, string>>({
    '/recent': total(counts?.[0]),
    '/collections': total(counts?.[1]),
    '/favorites': total(counts?.[2]),
    '/playlists': total(playlists.items.length, 'playlist'),
    '/downloads': downloads.activeCount
      ? downloads.activeCount + ' in progress'
      : total(counts?.[3]),
  });
</script>

<CollectionPage>
  {#snippet hub()}
    {#if query}
      <section class="mt-6">
        <h3 class="mb-2 text-lg font-semibold">Playlists</h3>
        {#each matches as item (item.id)}
          <a href={'/playlists/' + encodeURIComponent(item.id)} class="row">
            <PlaylistCover playlist={item} size={44} />
            <span class="min-w-0 flex-1 truncate">{item.name}</span>
            <ChevronRight class="size-4 shrink-0 text-zinc-500" />
          </a>
        {:else}
          <p class="py-3 text-sm text-zinc-400">No matching playlists</p>
        {/each}
      </section>
    {:else}
      <nav
        aria-label="Library categories"
        class="divide-y divide-zinc-800/70 rounded-xl border border-zinc-800 bg-zinc-900/35"
      >
        {#each libraryNavigation as link}
          <a href={link.href} class="row" aria-label={link.name}>
            <link.icon class="size-5 shrink-0 text-emerald-300" />
            <span class="grow">
              {link.name}
              <small>{summaries[link.href]}</small>
            </span>
            <ChevronRight class="size-4 shrink-0 text-zinc-500" />
          </a>
        {/each}
      </nav>
    {/if}
  {/snippet}
</CollectionPage>

<style>
  .row {
    display: flex;
    align-items: center;
    gap: 0.875rem;
    padding: 0.875rem 1rem;
    font-size: 0.9rem;
    font-weight: 500;
  }
  small {
    display: block;
    min-height: 1.17rem;
    font-size: 0.78rem;
    color: #a1a1aa;
    margin-top: 0.15rem;
    font-weight: 400;
  }
  .row:hover,
  .row:focus-visible {
    background: #27272a80;
  }
</style>
