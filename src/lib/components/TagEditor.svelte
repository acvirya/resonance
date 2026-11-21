<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { tick } from 'svelte';
  import { replaceCatalogueTrack } from '$lib/services/catalogue';
  import { metadataAi } from '$lib/services/metadata-ai';
  import {
    catalogueFields,
    changedMetadata,
    createMetadataDraft,
  } from '$lib/services/metadata-fields';
  import { editor } from '$lib/stores/editor.svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import MetadataFieldsEditor from './MetadataFieldsEditor.svelte';
  import Modal from './Modal.svelte';
  const track = editor.track!;
  const initial = catalogueFields(track);
  let draft = $state(createMetadataDraft(initial));
  let saving = $state(false);
  let confirmAi = $state(false);
  let error = $state('');
  $effect(() => {
    if (error) toasts.show(error);
  });
  let aiAction = $state<HTMLButtonElement>();
  const close = () => (editor.track = null);
  async function submit() {
    if (!track.youtubeId || saving || !draft.titles.some(({ name }) => name.trim())) return;
    saving = true;
    error = '';
    try {
      const edits = changedMetadata(draft, initial);
      if (Object.keys(edits).length) {
        const updated = await metadataAi.edit(track.youtubeId, edits);
        replaceCatalogueTrack(updated);
        void undo.refresh();
      }
      editor.track = null;
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }
  async function extract() {
    if (!track.youtubeId || saving) return;
    saving = true;
    error = '';
    try {
      await metadataAi.enqueue(track.youtubeId, true);
      toasts.show('Ekstraksi dijadwalkan. Tinjau hasilnya di Metadata Manager.', 'info');
      editor.track = null;
    } catch (failure) {
      error = String(failure);
    } finally {
      saving = false;
    }
  }
  async function reset() {
    if (!track.youtubeId || saving) return;
    saving = true;
    error = '';
    try {
      replaceCatalogueTrack(await metadataAi.reset(track.youtubeId));
      void undo.refresh();
      toasts.show('Metadata YouTube dipulihkan. Perubahan ini bisa di-Undo.', 'info');
      close();
    } catch (failure) {
      error = String(failure);
    } finally {
      saving = false;
    }
  }
  async function toggleAiConfirmation(show: boolean) {
    confirmAi = show;
    await tick();
    aiAction?.focus();
  }
</script>

<Modal title="Edit Metadata" width="2xl" busy={saving} onclose={close}>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void submit();
    }}
    class="min-w-0 space-y-4"
  >
    <fieldset class="min-w-0" disabled={saving}>
      <MetadataFieldsEditor bind:draft editAlbum />
    </fieldset>
    {#if track.youtubeId}
      <div class="-mt-2 space-y-2 text-right">
        {#if confirmAi}
          <p class="text-sm text-zinc-300">
            Jika disetujui di Metadata Manager, hasil AI dapat mengganti judul, artis, dan deskripsi
            konteks yang sudah diedit.
          </p>
          <div class="flex flex-wrap justify-end gap-2">
            <button
              bind:this={aiAction}
              type="button"
              class="button-secondary"
              disabled={saving}
              onclick={() => void extract()}
            >
              Queue AI extraction
            </button>
            <button
              type="button"
              class="button-secondary"
              disabled={saving}
              onclick={() => void toggleAiConfirmation(false)}
            >
              Keep editing
            </button>
          </div>
        {:else}
          <button
            bind:this={aiAction}
            type="button"
            class="min-h-10 rounded px-1 text-sm font-medium text-emerald-300 hover:underline disabled:opacity-50"
            disabled={saving}
            onclick={() => void toggleAiConfirmation(true)}
          >
            Extract with AI
          </button>
        {/if}
      </div>
    {/if}
    <div class="flex flex-wrap items-center gap-2">
      <button
        disabled={saving || !draft.titles.some(({ name }) => name.trim())}
        class="button-primary">{saving ? 'Saving...' : 'Save metadata'}</button
      >
      <button class="button-secondary" type="button" disabled={saving} onclick={close}>
        Cancel
      </button>
      {#if track.youtubeId && track.metadata}
        <button
          class="button-secondary"
          type="button"
          disabled={saving}
          onclick={() => void reset()}
        >
          Reset metadata
        </button>
      {/if}
    </div>
  </form>
</Modal>
