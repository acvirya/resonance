<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { onMount, tick } from 'svelte';
  import { replaceCatalogueTrack } from '$lib/services/catalogue';
  import { metadataAi } from '$lib/services/metadata-ai';
  import { editor } from '$lib/stores/editor.svelte';
  import { library } from '$lib/stores/library.svelte';
  const track = editor.track!;
  let title = $state(track.title);
  let artist = $state(track.artist ?? '');
  let album = $state(track.album ?? '');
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
      const updated = await library.action({ ...track, title, artist, album }, 'metadata');
      replaceCatalogueTrack(updated);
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
    class="max-h-[calc(100dvh-24px)] w-full max-w-lg min-w-0 space-y-4 overflow-y-auto rounded-2xl border border-zinc-700 bg-zinc-900 p-4 sm:p-6"
  >
    <h2 id="tag-editor-title" class="text-xl font-semibold">Edit Metadata</h2>
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      class="grid min-w-0 grid-cols-2 gap-3 [&_input]:min-h-11 [&_input]:text-sm [&_input]:text-white [&>label]:col-span-2 [&>label]:min-w-0 [&>label]:space-y-1.5 [&>label]:text-xs [&>label]:text-zinc-400"
    >
      <label
        >Title<input required bind:value={title} class="w-full rounded bg-zinc-800 p-2" /></label
      >
      <label>Artist<input bind:value={artist} class="w-full rounded bg-zinc-800 p-2" /></label>
      <label>Album<input bind:value={album} class="w-full rounded bg-zinc-800 p-2" /></label>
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
    {#if track.youtubeId}
      <div class="space-y-3 border-t border-zinc-700 pt-4">
        {#if confirmAi}
          <p class="text-sm text-zinc-300">
            Jika disetujui di Metadata Manager, hasil AI akan mengganti semua edit manual untuk lagu
            ini. Kolom tanpa bukti akan memakai metadata YouTube yang tersimpan.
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
