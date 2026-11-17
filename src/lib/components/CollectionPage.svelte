<script lang="ts">
  import { onDestroy } from 'svelte';
  import { untrack } from 'svelte';
  import TrackTable from './TrackTable.svelte';
  import SearchField from './SearchField.svelte';
  import EmptyState from './EmptyState.svelte';
  import OfflineFilter from './OfflineFilter.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { CollectionStore } from '$lib/stores/collection.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  let {
    scope = 'library',
    embedded = false,
  }: { scope?: 'library' | 'favorites' | 'downloaded'; embedded?: boolean } = $props();
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  const collection = new CollectionStore();
  const view = pageMemory.get(untrack(() => `collection:${scope}`));
  $effect(() => pageMemory.save(view));
  let previousFilter = JSON.stringify([view.search, view.offlineOnly]);
  $effect(() => {
    const filter = JSON.stringify([view.search, view.offlineOnly]);
    if (filter !== previousFilter) view.offset = 0;
    previousFilter = filter;
  });
  let title = $derived(
    scope === 'downloaded' ? 'Downloaded' : scope === 'library' ? 'Collections' : 'Favorites',
  );
  $effect(() => {
    const sort = `${preferences.value.sortField}:${preferences.value.sortOrder}`;
    if (view.sortKey && view.sortKey !== sort) view.offset = 0;
    view.sortKey = sort;
  });
  $effect(() => {
    const ready = library.ready;
    library.revision;
    const query = view.search;
    const offline = view.offlineOnly;
    const start = view.offset;
    const { sortField, sortOrder } = preferences.value;
    const timer = setTimeout(() => {
      if (ready)
        untrack(() => void collection.load(scope, query, sortField, sortOrder, start, offline));
    }, 150);
    return () => {
      clearTimeout(timer);
      collection.cancel();
    };
  });
  $effect(() => {
    if (collection.error) toasts.show(collection.error);
  });
  onDestroy(() => collection.cancel());
  function page(start: number) {
    view.offset = start;
    document.querySelector('main')?.scrollTo({ top: 0 });
  }
</script>

<div class={embedded ? 'min-w-0 space-y-6' : 'page-content'}>
  {#if !embedded}<header>
      <p class="mb-2 text-xs font-medium tracking-widest text-emerald-400 uppercase">
        Your collection
      </p>
      <h2 class="page-heading">{title}</h2>
      <p class="page-description">
        {collection.total}
        {scope === 'downloaded'
          ? 'lagu tersedia offline'
          : scope === 'favorites'
            ? 'lagu favorit'
            : 'tracks found in collection'}
      </p>
    </header>{:else}<p class="text-sm text-zinc-400">
      {collection.total} lagu tersedia offline
    </p>{/if}
  <SearchField
    bind:value={view.search}
    label={scope === 'downloaded'
      ? 'Search downloaded tracks'
      : scope === 'favorites'
        ? 'Cari favorit'
        : 'Search tracks'}
    placeholder="Cari judul, artis, atau album..."
  />
  {#if scope === 'favorites'}<OfflineFilter bind:value={view.offlineOnly} />{/if}
  {#if !library.ready}<p role="status" class="text-sm text-zinc-400">
      Menyiapkan collections...
    </p>{/if}
  {#if collection.busy}<p role="status" class="text-xs text-zinc-400">Memuat koleksi...</p>{/if}
  {#if collection.tracks.length}
    <TrackTable
      tracks={collection.tracks}
      indexOffset={collection.offset}
      resetKey={collection.queryKey}
    />
  {:else if library.ready && !collection.busy}
    <EmptyState
      title={view.search
        ? 'Tidak ada lagu yang cocok'
        : scope === 'downloaded'
          ? 'Belum ada lagu tersedia offline'
          : scope === 'favorites'
            ? 'Belum ada lagu favorit'
            : 'Collections Anda masih kosong'}
      description={scope === 'downloaded'
        ? 'Download lagu melalui menu ⋯ untuk mendengarkannya secara offline. Menghapus riwayat download tidak menghapus audio yang tersimpan.'
        : scope === 'favorites'
          ? 'Ketuk ikon hati pada lagu yang Anda sukai.'
          : 'Cari musik di Explore lalu pilih Add to collections. Download tersedia untuk mendengarkan secara offline.'}
    >
      <a class="button-secondary" href="/explore">Temukan musik</a>
    </EmptyState>
  {/if}
  {#if collection.total > collection.pageSize}
    <nav
      aria-label={scope === 'downloaded' ? 'Downloaded pages' : 'Collection pages'}
      class="flex flex-wrap items-center justify-between gap-3 border-t border-zinc-800 pt-4 text-xs text-zinc-400"
    >
      <span
        >{collection.offset + 1}–{Math.min(
          collection.offset + collection.tracks.length,
          collection.total,
        )} / {collection.total}</span
      >
      <div class="flex gap-2">
        <button
          class="button-secondary"
          disabled={collection.offset === 0 || collection.busy}
          onclick={() => page(Math.max(0, collection.offset - collection.pageSize))}
          >Previous page</button
        >
        <button
          class="button-secondary"
          disabled={collection.offset + collection.pageSize >= collection.total || collection.busy}
          onclick={() => page(collection.offset + collection.pageSize)}>Next page</button
        >
      </div>
    </nav>
  {/if}
</div>
