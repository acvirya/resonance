<script lang="ts">
  import { onMount } from 'svelte';
  import { library } from '$lib/stores/library.svelte';
  const track = library.pendingRemoval!;
  let dialog: HTMLDivElement;
  let saving = $state(false);
  onMount(() => {
    const previous = document.activeElement;
    dialog.querySelector<HTMLButtonElement>('button')?.focus();
    return () => {
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus({ preventScroll: true });
    };
  });
  function keydown(event: KeyboardEvent) {
    event.stopPropagation();
    if (event.key === 'Escape' && !saving) library.pendingRemoval = null;
    if (event.key !== 'Tab') return;
    const controls = [...dialog.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
    if (!controls.length) {
      event.preventDefault();
      return;
    }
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
  async function remove() {
    if (saving) return;
    saving = true;
    try {
      if (await library.remove(track)) library.pendingRemoval = null;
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
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="remove-library-title"
    aria-describedby="remove-library-description"
    tabindex="-1"
    onkeydown={keydown}
    class="max-h-[calc(100dvh-24px)] w-full max-w-md space-y-4 overflow-y-auto rounded-2xl border border-zinc-700 bg-zinc-900 p-4 sm:p-6"
  >
    <h2 id="remove-library-title" class="text-lg font-semibold">Remove from Collections?</h2>
    <p class="text-sm font-medium break-words">{track.title}</p>
    <p id="remove-library-description" class="text-sm leading-relaxed text-zinc-400">
      Lagu akan dihapus dari Collections, Favorites, dan semua playlist. Download, cache, serta
      cover di perangkat juga dihapus. Riwayat pemutaran tetap tersimpan.
    </p>
    <p class="text-xs leading-relaxed text-zinc-500">
      Undo tersedia melalui menu Resonance (maksimal 50 perubahan selama 24 jam). Audio dan cover
      yang dihapus disimpan sementara sampai riwayat Undo berakhir.
    </p>
    <div class="flex flex-wrap justify-end gap-2">
      <button
        class="button-secondary"
        disabled={saving}
        onclick={() => (library.pendingRemoval = null)}>Cancel</button
      >
      <button
        class="button-secondary border-rose-500/40 text-rose-400 hover:bg-rose-500/10"
        disabled={saving}
        onclick={() => void remove()}>{saving ? 'Removing...' : 'Remove from Collections'}</button
      >
    </div>
  </div>
</div>
