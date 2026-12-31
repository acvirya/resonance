<script lang="ts">
  import { queue } from '$lib/playback/queue.svelte';
  import { page } from '$app/state';
  import { playlists, playlistIcons, playlistColors, type PlaylistCoverChange } from '$lib/stores/playlists.svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { CollectionStore, trackRowHeight } from '$lib/stores/collection.svelte';
  import { onDestroy } from 'svelte';
  import { library } from '$lib/stores/library.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { playlistSummary, playlistMenu } from '$lib/services/playlist-actions';
  import PlaylistCover from '$lib/components/PlaylistCover.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import {
    ArrowLeft,
    Download,
    Play,
    Pin,
    MoreHorizontal,
    Pencil,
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
  const tracks = new CollectionStore();
  const native = isTauri();
  let resultKey = $state('');
  $effect(() => {
    const id = playlist?.id;
    const path = page.url.pathname + page.url.search;
    playlists.revision;
    library.revision;
    const timer = setTimeout(() => {
      if (!native || !id) return;
      const changed = id !== resultKey;
      resultKey = id;
      tracks.configure(
        { playlistId: id },
        changed ? Math.floor(pageMemory.get(path).scroll / trackRowHeight) : undefined,
      );
    }, 100);
    return () => clearTimeout(timer);
  });
  onDestroy(() => tracks.stop());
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
  const count = $derived(playlist?.trackCount ?? playlist?.tracks.length ?? 0);
  type Editor =
    | { id: string; kind: 'cover' }
    | { id: string; kind: 'name'; name: string; saving: boolean };
  let editor = $state<Editor>();

  $effect(() => {
    if (editor && editor.id !== playlist?.id) editor = undefined;
  });

  async function rename() {
    const draft = editor;
    if (draft?.kind !== 'name' || draft.id !== playlist?.id || draft.saving || !draft.name.trim())
      return;
    draft.saving = true;
    try {
      await playlists.rename(draft.id, draft.name);
      if (editor === draft) editor = undefined;
    } catch (error) {
      toasts.show(error);
      if (playlist?.id === draft.id) draft.name = playlist.name;
    } finally {
      draft.saving = false;
    }
  }
  function changeCover(change: PlaylistCoverChange) {
    if (playlist) {
      try {
        playlists.setCover(playlist.id, change);
      } catch (error) {
        toasts.show(error);
      }
    }
  }
</script>

<div class="page-content">
  <PageHeader title={playlist?.name ?? 'Playlist'}>
    {#snippet leading()}
      <a
        href="/playlists"
        class="icon-button size-8"
        aria-label="All playlists"
        title="All playlists"
      >
        <ArrowLeft class="h-4 w-4" />
      </a>
    {/snippet}
    {#snippet trailing()}
      {#if playlist}
        <button class="icon-button size-8" aria-label="Rename playlist" title="Rename playlist"
          onclick={() => editor = { id: playlist.id, kind: 'name', name: playlist.name, saving: false }}>
          <Pencil class="size-4" />
        </button>
        <button class="icon-button size-8" aria-label="Playlist actions"
          onclick={(e) => playlistMenu(e, playlist)}><MoreHorizontal class="size-5" /></button>
      {/if}
    {/snippet}
  </PageHeader>
  {#if playlist}
    <div class="mb-4 flex min-w-0 items-center gap-3 sm:gap-5">
      <button class="group relative shrink-0 rounded-xl" aria-label="Customize playlist cover"
        onclick={() => editor = { id: playlist.id, kind: 'cover' }}>
        <PlaylistCover {playlist} size={80} />
        <span class="absolute right-1 bottom-1 rounded-md bg-black/70 p-1 text-white">
          <Pencil class="size-3.5" />
        </span>
      </button>
      <div class="min-w-0 space-y-2">
        <p class="text-sm text-zinc-400">
          {playlistSummary(playlist)}
        </p>
        <div class="flex items-center gap-1 sm:gap-2">
          <button class="button-primary !px-2 sm:!px-3" disabled={!count}
            onclick={() => void queue.playPlaylist(playlist.id)}><Play class="size-4" />Play all</button>
          <button class="icon-button !size-9 sm:!size-11" disabled={!count} aria-label="Download playlist" title="Download playlist"
            onclick={() => void playlists.download(playlist.id)}><Download class="size-5" /></button>
          <button class="icon-button !size-9 sm:!size-11" aria-pressed={!!playlist.pinned}
            aria-label={playlist.pinned ? 'Unpin playlist' : 'Pin playlist'}
            title={playlist.pinned ? 'Unpin playlist' : 'Pin playlist'}
            onclick={() => playlists.pin(playlist.id)}>
            <Pin class="size-5 {playlist.pinned ? 'fill-emerald-400 text-emerald-400' : ''}" />
          </button>
        </div>
      </div>
    </div>
    {#if editor?.kind === 'name' && editor.id === playlist.id}
      {@const draft = editor}
      <Modal title="Rename playlist" busy={draft.saving} onclose={() => editor = undefined}>
        <form class="space-y-3" onsubmit={(event) => { event.preventDefault(); void rename(); }}>
          <input class="field" aria-label="Playlist name" bind:value={draft.name} maxlength="200" disabled={draft.saving} required />
          <button class="button-primary" disabled={draft.saving || !draft.name.trim()}>Save name</button>
        </form>
      </Modal>
    {:else if editor?.kind === 'cover' && editor.id === playlist.id}
      <Modal title="Edit cover" onclose={() => editor = undefined}>
        <section class="space-y-4" aria-label="Playlist cover options">
          <p class="text-sm text-zinc-400">
            Choose an icon and color, or use the artwork from the first track that has it.
          </p>
          <div class="flex flex-wrap gap-2">
            {#each playlistIcons as icon}{@const Icon = icons[icon]}<button
                class="icon-button border border-zinc-700"
                aria-label={`Cover icon ${icon}`}
                aria-pressed={playlist.cover?.icon === icon}
                onclick={() => changeCover({ icon })}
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
                onclick={() => changeCover({ color })}
              ></button>{/each}
          </div>
          <button class="button-secondary" onclick={() => changeCover(null)}
            >Use track artwork</button
          >
        </section>
      </Modal>
    {/if}
    {#if !native || resultKey === playlist.id}
      {@const playlistId = playlist.id}
      {#key playlistId}
        <TrackTable
          {playlistId}
          source={native ? tracks : undefined}
          tracks={native ? undefined : playlist.tracks}
          onRemove={(track) =>
            void playlists
              .changeTracks([track], 'playlist-remove', playlistId)
              .catch((error) => toasts.show(error))}
        />
      {/key}
    {/if}
    {#if native && (resultKey !== playlist.id || (tracks.total === null && !tracks.error))}
      <p role="status" class="text-sm text-zinc-400">Loading tracks…</p>
    {:else if (native ? tracks.total : playlist.tracks.length) === 0}
      <EmptyState
        title="This playlist is empty"
        description="Use Add to playlist on a track in Collections or Explore."
      />
    {/if}
  {:else}<EmptyState
      title="Playlist not found"
      description="This playlist may have been deleted."
    />{/if}
</div>
