<script lang="ts">
  import { playlists } from '$lib/stores/playlists.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { playlistMenu, playlistDuration } from '$lib/services/playlist-actions';
  import { MoreHorizontal, Pin, Plus } from 'lucide-svelte';
  import Modal from '$lib/components/Modal.svelte';
  import PlaylistCover from '$lib/components/PlaylistCover.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  const view = pageMemory.get('/playlists');
  $effect(() => pageMemory.save(view));
  let open = $state(false);
  let name = $state('');
  let creating = $state(false);
  const filtered = $derived(
    playlists.items.filter((p) =>
      p.name.toLocaleLowerCase().includes(view.search.trim().toLocaleLowerCase()),
    ),
  );
  async function create() {
    if (creating) return;
    creating = true;
    try {
      await playlists.create(name);
      name = '';
      view.search = '';
      open = false;
    } catch (error) {
      toasts.show(error);
    } finally {
      creating = false;
    }
  }
</script>

<div class="page-content">
  <PageHeader back="Library" title="Playlists">
    {#snippet trailing()}
      <button type="button" class="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-zinc-800/70 px-2.5 text-xs font-medium hover:bg-zinc-800 sm:text-sm" onclick={() => open = true}>
        <Plus class="size-4" />New Playlist
      </button>
    {/snippet}
    <SearchField
      bind:value={view.search}
      label="Search playlists"
      placeholder="Search by playlist name…"
    />
  </PageHeader>
  {#if open}
  <Modal title="New Playlist" busy={creating} onclose={() => { open = false; name = ''; }}>
  <form
    class="flex flex-col gap-3"
    onsubmit={(e) => {
      e.preventDefault();
      void create();
    }}
  >
    <input
      class="field min-w-0 flex-1"
      aria-label="Playlist name"
      placeholder="New playlist name"
      bind:value={name}
      required
      disabled={creating}
      maxlength="200"
    />
    <button class="button-primary self-end" disabled={creating || !name.trim()}>Create playlist</button>
  </form>
  </Modal>
  {/if}
  <div class="divide-y divide-zinc-800/70" aria-label="Playlist collection">
    {#each filtered as playlist (playlist.id)}
      <div
        class="flex min-w-0 items-center gap-3 py-3 hover:bg-zinc-900/60"
        oncontextmenu={(e) => playlistMenu(e, playlist)}
        role="group"
        aria-label={playlist.name}
      >
        <button
          class="shrink-0 rounded-xl focus-visible:ring-2 focus-visible:ring-emerald-400"
          aria-label={`Play ${playlist.name}`}
          disabled={!(playlist.trackCount ?? playlist.tracks.length)}
          onclick={() => void playlists.play(playlist.id)}><PlaylistCover {playlist} size={48} /></button
        >
        <a
          href={`/playlists/${encodeURIComponent(playlist.id)}`}
          class="min-w-0 flex-1 py-2"
          aria-label={`Open ${playlist.name}`}
        >
          <p class="flex items-center gap-2 text-sm font-semibold">
            <span class="truncate">{playlist.name}</span>{#if playlist.pinned}<Pin
                class="h-3.5 w-3.5 shrink-0 text-emerald-400"
              />{/if}
          </p>
          <p class="mt-1 text-xs text-zinc-400">
            {playlist.trackCount ?? playlist.tracks.length} tracks &middot; {playlistDuration(
              playlist,
            )}
          </p>
        </a>
        <button
          class="icon-button shrink-0"
          aria-label={`Actions for playlist ${playlist.name}`}
          onclick={(e) => playlistMenu(e, playlist)}><MoreHorizontal class="h-5 w-5" /></button
        >
      </div>
    {:else}<EmptyState
        title={view.search ? 'Playlist not found' : 'No playlists yet'}
        description="Create a playlist and add tracks from their action menus."
      />{/each}
  </div>
</div>
