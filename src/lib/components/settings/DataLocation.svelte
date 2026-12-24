<script module lang="ts">
  type Location = { current: string; pending: string | null; warning: string | null };
  let location = $state<Location>();
  let busy = $state(false);
</script>

<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { open } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import Modal from '$lib/components/Modal.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';

  let destination = $state<string>();

  onMount(() => {
    if (!location) {
      void invoke<string>('app_platform').then(async (platform) => {
        if (platform === 'windows') location = await invoke<Location>('storage_location');
      }).catch((error) => toasts.show(error));
    }
  });

  async function choose() {
    busy = true;
    try {
      const folder = await open({ directory: true, multiple: false, title: 'Choose a folder for Resonance data' });
      if (typeof folder === 'string') destination = folder;
    } catch (error) {
      toasts.show(error);
    } finally {
      busy = false;
    }
  }

  async function schedule(parent: string | null) {
    if (busy) return;
    busy = true;
    try {
      location = await invoke<Location>('schedule_storage_move', { parent });
      destination = undefined;
    } catch (error) {
      toasts.show(error);
    } finally {
      busy = false;
    }
  }
</script>

{#if location}
  <div class="grid gap-2 text-sm">
    <strong>Library location</strong>
    <p class="break-all text-zinc-300">{location.current}</p>
    {#if location.warning}
      <p class="text-amber-300" role="alert">{location.warning}</p>
    {/if}
    {#if location.pending}
      <p role="status" class="break-words text-zinc-300">
        Move scheduled to {location.pending}. Quit Resonance from the system tray and reopen it.
        Keep the drive connected until the move finishes.
      </p>
      <button class="button-secondary justify-self-start" disabled={busy} onclick={() => schedule(null)}>Cancel move</button>
    {:else}
      <button class="button-secondary justify-self-start" disabled={busy} onclick={choose}>
        {busy ? 'Checking folder…' : 'Move library data'}
      </button>
    {/if}
  </div>
{/if}

{#if destination}
  <Modal title="Move library data?" {busy} onclose={() => destination = undefined}>
    <p class="break-words text-sm text-zinc-300">
      On the next launch, Resonance will create a folder inside {destination} for your catalogue,
      downloads, cache, backups, listening history and analysis data. It will verify the copy
      before deleting the originals. A large library may take time to open.
    </p>
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={busy} onclick={() => destination = undefined}>Cancel</button>
      <button class="button-primary" disabled={busy} onclick={() => schedule(destination!)}>
        {busy ? 'Checking folder…' : 'Move on next launch'}
      </button>
    </div>
  </Modal>
{/if}
