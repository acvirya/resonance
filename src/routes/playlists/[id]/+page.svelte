<script lang="ts">
  import { page } from '$app/state';
  import { playlists, playlistIcons, playlistColors } from '$lib/stores/playlists.svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { cataloguePageSize, queryCatalogue } from '$lib/services/catalogue-query';
  import type { Track } from '$lib/types/music';
  import { library } from '$lib/stores/library.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { playlistDuration, playlistMenu } from '$lib/services/playlist-actions';
  import PlaylistCover from '$lib/components/PlaylistCover.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import OfflineFilter from '$lib/components/OfflineFilter.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  const view = $derived(pageMemory.get(`/playlists/${page.params.id}`));
  $effect(() => pageMemory.save(view));
  const previousFilters = new Map<string, boolean>();
  $effect(() => {
    const id = page.params.id!;
    const old = previousFilters.get(id);
    if (old !== undefined && old !== view.offlineOnly) view.offset = 0;
    previousFilters.set(id, view.offlineOnly);
  });
  import {
    ArrowLeft,
    Download,
    Play,
    Pin,
    MoreHorizontal,
    Palette,
    Music,
    Heart,
    Star,
    Headphones,
    Disc3,
    Moon,
    Sun,
    Flame,
  } from 'lucide-svelte';
  const playlist = $derived(playlists.items.find((p) => p.id === page.params.id));
  let tracks = $state.raw<Track[]>([]),
    total = $state(0);
  let resultKey = $state('');
  let request = 0;
  $effect(() => {
    const id = playlist?.id;
    const start = view.offset;
    const offline = view.offlineOnly;
    playlists.revision;
    library.revision;
    const revision = ++request;
    if (!id) {
      tracks = [];
      return;
    }
    if (!isTauri()) {
      const visible = (playlist?.tracks ?? []).filter(
        (track) => !offline || library.snapshot(track).downloaded,
      );
      tracks = visible;
      total = visible.length;
      return;
    }
    void queryCatalogue({
      playlistId: id,
      offset: start,
      limit: cataloguePageSize,
      offlineOnly: offline,
    })
      .then((page) => {
        if (revision !== request) return;
        resultKey = `${id}:${start}:${offline}`;
        tracks = page.tracks;
        total = page.total;
        tracks.forEach((track) => library.remember(track));
        if (start > 0 && start >= total)
          view.offset = Math.max(0, Math.floor((total - 1) / cataloguePageSize) * cataloguePageSize);
      })
      .catch((error) => toasts.show(error));
    return () => {
      request++;
    };
  });
  const icons = {
    music: Music,
    heart: Heart,
    star: Star,
    headphones: Headphones,
    disc: Disc3,
    moon: Moon,
    sun: Sun,
    flame: Flame,
  };
  let editCover = $state(false);
  function cover(icon: string, color: string) {
    if (playlist) {
      try {
        playlists.setCover(playlist.id, { icon, color });
      } catch (error) {
        toasts.show(error);
      }
    }
  }
</script>

<div class="page-content">
  <a
    href="/playlists"
    class="inline-flex min-h-11 items-center gap-2 self-start text-sm text-zinc-400 hover:text-white"
    ><ArrowLeft class="h-4 w-4" />All playlists</a
  >
  {#if playlist}
    <header class="flex min-w-0 flex-col gap-4 sm:flex-row sm:items-center">
      <button
        class="self-start rounded-xl focus-visible:ring-2 focus-visible:ring-emerald-400"
        aria-label="Customize playlist cover"
        onclick={() => (editCover = !editCover)}><PlaylistCover {playlist} size={112} /></button
      >
      <div class="min-w-0 flex-1 space-y-3">
        <p class="text-xs font-medium tracking-widest text-emerald-400 uppercase">Playlist</p>
        <h2 class="page-heading break-words">{playlist.name}</h2>
        <p class="text-sm text-zinc-400">
          {playlist.trackCount ?? playlist.tracks.length} tracks &middot; {playlistDuration(
            playlist,
          )}
        </p>
      </div>
    </header>
    <div class="flex flex-wrap gap-2">
      <button
        class="button-secondary"
        disabled={!(playlist.trackCount ?? playlist.tracks.length)}
        onclick={() => void playlists.download(playlist.id)}
        ><Download class="h-4 w-4" />Download playlist</button
      >
      <button
        class="button-primary"
        disabled={!(playlist.trackCount ?? playlist.tracks.length)}
        onclick={() => void playlists.play(playlist.id)}><Play class="h-4 w-4" />Play all</button
      >
      <button
        class="button-secondary"
        aria-pressed={!!playlist.pinned}
        onclick={() => playlists.pin(playlist.id)}
        ><Pin class="h-4 w-4" />{playlist.pinned ? 'Unpin playlist' : 'Pin playlist'}</button
      >
      <button
        class="button-secondary"
        aria-expanded={editCover}
        onclick={() => (editCover = !editCover)}><Palette class="h-4 w-4" />Edit cover</button
      >
      <button
        class="icon-button"
        aria-label="Playlist actions"
        onclick={(e) => playlistMenu(e, playlist)}><MoreHorizontal class="h-5 w-5" /></button
      >
    </div>
    <label class="max-w-lg space-y-2 text-xs text-zinc-400"
      >Nama playlist<input
        class="field"
        aria-label="Rename playlist"
        value={playlist.name}
        maxlength="200"
        onchange={(e) => {
          try {
            playlists.rename(playlist.id, e.currentTarget.value);
          } catch (error) {
            toasts.show(error);
            e.currentTarget.value = playlist.name;
          }
        }}
      /></label
    >
    {#if editCover}
      <section class="panel space-y-4" aria-label="Playlist cover options">
        <p class="text-sm text-zinc-400">
          Pilih ikon dan warna, atau gunakan cover lagu pertama yang memiliki artwork.
        </p>
        <div class="flex flex-wrap gap-2">
          {#each playlistIcons as icon}{@const Icon = icons[icon]}<button
              class="icon-button border border-zinc-700"
              aria-label={`Cover icon ${icon}`}
              aria-pressed={playlist.cover?.icon === icon}
              onclick={() => cover(icon, playlist.cover?.color ?? playlistColors[0])}
              ><Icon class="h-5 w-5" /></button
            >{/each}
        </div>
        <div class="flex flex-wrap gap-2">
          {#each playlistColors as color}<button
              class="h-11 w-11 rounded-full border-2"
              style:background={color}
              style:border-color={playlist.cover?.color === color ? '#fff' : 'transparent'}
              aria-label={`Cover color ${color}`}
              aria-pressed={playlist.cover?.color === color}
              onclick={() => cover(playlist.cover?.icon ?? 'music', color)}
            ></button>{/each}
        </div>
        <button class="button-secondary" onclick={() => playlists.setCover(playlist.id, null)}
          >Use track artwork</button
        >
      </section>
    {/if}
    <OfflineFilter bind:value={view.offlineOnly} />
    {#if tracks.length}<TrackTable
        playlistId={playlist.id}
        resetKey={resultKey}
        {tracks}
        indexOffset={view.offset}
        onRemove={(index) => playlists.removeTrack(playlist.id, index, tracks[index])}
      />{:else}<EmptyState
        title="Playlist masih kosong"
        description="Tambahkan lagu melalui menu Add to playlist di Collections atau Explore."
      />{/if}
    {#if total > cataloguePageSize}<nav
        aria-label="Playlist pages"
        class="flex flex-wrap items-center justify-between gap-3 text-xs text-zinc-400"
      >
        <span>{view.offset + 1}–{Math.min(view.offset + tracks.length, total)} / {total}</span>
        <div class="flex gap-2">
          <button
            class="button-secondary"
            disabled={view.offset === 0}
            onclick={() => (view.offset = Math.max(0, view.offset - cataloguePageSize))}>Previous page</button
          >
          <button
            class="button-secondary"
            disabled={view.offset + cataloguePageSize >= total}
            onclick={() => (view.offset += cataloguePageSize)}>Next page</button
          >
        </div>
      </nav>{/if}
  {:else}<EmptyState
      title="Playlist tidak ditemukan"
      description="Playlist ini mungkin telah dihapus."
    />{/if}
</div>
