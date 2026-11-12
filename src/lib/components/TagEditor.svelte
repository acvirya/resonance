<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { onMount } from 'svelte';
  import { online } from '$lib/stores/online.svelte';
  import { editor } from '$lib/stores/editor.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { queue } from '$lib/stores/queue.svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  const track = editor.track!;
  let title = $state(track.title);
  let artist = $state(track.artist ?? '');
  let album = $state(track.album ?? '');
  let albumArtist = $state(track.albumArtist ?? '');
  let genre = $state(track.genre ?? '');
  let year = $state(track.year);
  let trackNumber = $state(track.trackNumber);
  let discNumber = $state(track.discNumber);
  let saving = $state(false);
  let error = $state('');
  $effect(() => {
    if (error) toasts.show(error);
  });
  let dialog: HTMLDivElement;
  onMount(() => {
    const previous = document.activeElement;
    dialog.querySelector('input')?.focus();
    return () => {
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus({ preventScroll: true });
    };
  });
  function keydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.stopPropagation();
      if (!saving) editor.track = null;
    }
    if (event.key !== 'Tab') return;
    const controls = [
      ...dialog.querySelectorAll<HTMLElement>('input:not(:disabled), button:not(:disabled)'),
    ];
    const first = controls[0],
      last = controls.at(-1);
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  }
  async function submit() {
    saving = true;
    error = '';
    try {
      const updated = await library.action(
        { ...track, title, artist, album, albumArtist, genre, year, trackNumber, discNumber },
        'metadata',
      );
      library.replaceTrack(updated);
      online.replaceTrack(updated);
      playlists.replaceTrack(updated);
      queue.queue = queue.queue.map((t) =>
        t.id === updated.id ? { ...updated, queueEntryId: t.queueEntryId } : t,
      );
      if (queue.currentTrack?.id === updated.id)
        queue.currentTrack = { ...updated, queueEntryId: queue.currentTrack.queueEntryId };
      editor.track = null;
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-3 backdrop-blur-sm sm:p-6"
>
  <div
    bind:this={dialog}
    onkeydown={keydown}
    role="dialog"
    tabindex="-1"
    aria-modal="true"
    aria-labelledby="tag-editor-title"
    class="max-h-[calc(100dvh-24px)] w-full max-w-lg min-w-0 space-y-4 overflow-y-auto rounded-2xl border border-zinc-700 bg-zinc-900 p-4 sm:p-6"
  >
    <h2 id="tag-editor-title" class="text-xl font-semibold">Edit Metadata</h2>
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      class="grid min-w-0 grid-cols-2 gap-3 [&_input]:min-h-11 [&_input]:text-sm [&_input]:text-white [&>label]:min-w-0 [&>label]:space-y-1.5 [&>label]:text-xs [&>label]:text-zinc-400"
    >
      <label
        >Title<input required bind:value={title} class="w-full rounded bg-zinc-800 p-2" /></label
      >
      <label>Artist<input bind:value={artist} class="w-full rounded bg-zinc-800 p-2" /></label>
      <label>Album<input bind:value={album} class="w-full rounded bg-zinc-800 p-2" /></label>
      <label
        >Album artist<input
          bind:value={albumArtist}
          class="w-full rounded bg-zinc-800 p-2"
        /></label
      >
      <label>Genre<input bind:value={genre} class="w-full rounded bg-zinc-800 p-2" /></label>
      <label
        >Year<input
          type="number"
          min="1"
          max="9999"
          bind:value={year}
          class="w-full rounded bg-zinc-800 p-2"
        /></label
      >
      <label
        >Track number<input
          type="number"
          min="1"
          bind:value={trackNumber}
          class="w-full rounded bg-zinc-800 p-2"
        /></label
      >
      <label
        >Disc number<input
          type="number"
          min="1"
          bind:value={discNumber}
          class="w-full rounded bg-zinc-800 p-2"
        /></label
      >
      <button disabled={saving} class="button-primary mt-2"
        >{saving ? 'Saving...' : 'Save metadata'}</button
      >
      <button
        class="button-secondary mt-2"
        type="button"
        disabled={saving}
        onclick={() => (editor.track = null)}>Cancel</button
      >
    </form>
  </div>
</div>
