<script lang="ts">
  import { onMount } from 'svelte';
  import { getUiPlatform } from '$lib/platform';
  import { updates } from '$lib/stores/app-updates.svelte';
  import Drawer from './Drawer.svelte';

  const platform = getUiPlatform();
  const status = $derived(updates.status);
  const busy = $derived(updates.busy);
  const progress = $derived(updates.progress);
  onMount(() => updates.connect(platform));
</script>

{#if updates.confirm && status?.offer}
  <Drawer
    label="Application update"
    heading={`${status.offer.rollback ? 'Rollback' : 'Update'} Resonance ${status.offer.version}`}
    {busy}
    onclose={() => (updates.confirm = false)}
  >
    <div class="min-h-0 space-y-5 overflow-y-auto px-5 pt-2 pb-5">
      {#if updates.android}
        <p class="text-sm text-zinc-400">
          Download the ARM64 APK from the official GitHub release and open it to install. Android
          will ask for confirmation.
        </p>
      {:else}
        <p class="text-sm text-zinc-400">
          Resonance will back up your catalogue and close to install the selected version and its
          bundled extractors.
        </p>
      {/if}
      {#if status.offer.rollback}<p class="text-sm text-amber-300">
          Rollback installs an earlier application version. Your catalogue stays on its current
          schema. Use a backup if the older version cannot read it.
        </p>{/if}
      {#if status.offer.notes}<p
          class="max-h-60 overflow-y-auto text-sm whitespace-pre-wrap text-zinc-300"
        >
          {status.offer.notes}
        </p>{/if}
      {#if progress}<p class="text-sm text-emerald-300" role="status">
          {progress.phase === 'installing'
            ? 'Installing the verified package…'
            : `Downloading update: ${(progress.received / 1024 ** 2).toFixed(1)} MB${progress.total ? ` / ${(progress.total / 1024 ** 2).toFixed(1)} MB` : ''}`}
        </p>{/if}
      <div class="flex flex-wrap gap-3">
        <button
          class="button-secondary"
          data-drawer-focus
          disabled={busy}
          onclick={() => (updates.confirm = false)}>Cancel</button
        >
        <button class="button-primary" disabled={busy} onclick={() => void updates.install()}
          >{busy
            ? 'Processing…'
            : updates.android
              ? 'Open GitHub release'
              : 'Verify and install'}</button
        >
      </div>
    </div>
  </Drawer>
{/if}
