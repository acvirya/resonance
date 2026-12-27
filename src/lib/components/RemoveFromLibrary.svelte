<script lang="ts">
  import { library } from '$lib/stores/library.svelte';
  import { removeTrack } from '$lib/services/track-batch';
  import Modal from './Modal.svelte';
  const track = library.pendingRemoval!;
  const descriptionId = $props.id();
  let saving = $state(false);
  const close = () => (library.pendingRemoval = null);
  async function remove() {
    if (saving) return;
    saving = true;
    try {
      if (await removeTrack(track, 'remove')) library.pendingRemoval = null;
    } finally {
      saving = false;
    }
  }
</script>

<Modal title="Remove from Collections?" {descriptionId} busy={saving} onclose={close}>
  <div class="space-y-4">
    <p class="text-sm font-medium break-words">{track.title}</p>
    <p id={descriptionId} class="text-sm leading-relaxed text-zinc-400">
      This track will be removed from Collections, Favorites, and all playlists. Its downloads,
      cached audio, saved artwork, and recommendation data will also be removed. Playback history is preserved.
    </p>
    <p class="text-xs leading-relaxed text-zinc-500">
      Undo is available in Settings for up to 50 changes within 24 hours. Removed audio
      and artwork are kept temporarily until Undo expires.
    </p>
    <div class="flex flex-wrap justify-end gap-2">
      <button class="button-secondary" data-initial-focus disabled={saving} onclick={close}
        >Cancel</button
      >
      <button
        class="button-secondary border-rose-500/40 text-rose-400 hover:bg-rose-500/10"
        disabled={saving}
        onclick={() => void remove()}>{saving ? 'Removing...' : 'Remove from Collections'}</button
      >
    </div>
  </div>
</Modal>
