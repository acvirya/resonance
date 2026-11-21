<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { onMount, tick } from 'svelte';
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
  const track = editor.track!;
  const initial = catalogueFields(track);
  let draft = $state(createMetadataDraft(initial));
  let saving = $state(false);
  let confirmAi = $state(false);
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
      ...dialog.querySelectorAll<HTMLElement>(
        'input:not(:disabled), textarea:not(:disabled), select:not(:disabled), button:not(:disabled)',
      ),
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
  async function toggleAiConfirmation(show: boolean) {
    confirmAi = show;
    await tick();
    dialog.querySelector<HTMLElement>('[data-ai-action]')?.focus();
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
    class="max-h-[calc(100dvh-24px)] w-full max-w-2xl min-w-0 space-y-4 overflow-y-auto rounded-2xl border border-zinc-700 bg-zinc-900 p-4 sm:p-6"
  >
    <h2 id="tag-editor-title" class="text-xl font-semibold">Edit Metadata</h2>
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      class="min-w-0 space-y-4"
    >
      <fieldset class="min-w-0" disabled={saving}>
        {#if track.album}
          <dl class="mb-3 text-sm">
            <dt class="text-zinc-400">Album ? YouTube Music</dt>
            <dd class="wrap-anywhere">{track.album}</dd>
          </dl>
        {/if}
        <MetadataFieldsEditor bind:draft />
      </fieldset>
      <div class="flex flex-wrap gap-2">
        <button
          disabled={saving || !draft.titles.some(({ name }) => name.trim())}
          class="button-primary">{saving ? 'Saving...' : 'Save metadata'}</button
        >
        <button
          class="button-secondary"
          type="button"
          disabled={saving}
          onclick={() => (editor.track = null)}>Cancel</button
        >
      </div>
    </form>
    {#if track.youtubeId}
      <div class="space-y-3 border-t border-zinc-700 pt-4">
        {#if confirmAi}
          <p class="text-sm text-zinc-300">
            Jika disetujui di Metadata Manager, hasil AI dapat mengganti judul, artis, dan deskripsi
            konteks yang sudah diedit.
          </p>
          <div class="flex flex-wrap gap-2">
            <button
              data-ai-action
              class="button-secondary"
              disabled={saving}
              onclick={() => void extract()}
            >
              Queue AI extraction
            </button>
            <button
              class="button-secondary"
              disabled={saving}
              onclick={() => void toggleAiConfirmation(false)}
            >
              Keep editing
            </button>
          </div>
        {:else}
          <button
            data-ai-action
            class="button-secondary"
            disabled={saving}
            onclick={() => void toggleAiConfirmation(true)}
          >
            Extract with AI
          </button>
        {/if}
      </div>
    {/if}
  </div>
</div>
