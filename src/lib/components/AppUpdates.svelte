<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { toasts } from '$lib/stores/toasts.svelte';
  import Drawer from './Drawer.svelte';
  import SettingsSection from './settings/SettingsSection.svelte';
  type Offer = { id: string; version: string; notes: string; rollback: boolean };
  let status = $state<{ configured: boolean; currentVersion: string; offer: Offer | null } | null>(
    null,
  );
  let busy = $state(false);
  let confirm = $state(false);
  let progress = $state<{ received: number; total?: number; phase: string } | null>(null);
  let message = $state('');
  onMount(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void invoke<NonNullable<typeof status>>('update_status')
      .then((value) => {
        if (!disposed) status = value;
      })
      .catch((e) => toasts.show(e));
    void listen<NonNullable<typeof progress>>('update-progress', ({ payload }) => {
      if (!disposed) progress = payload;
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((e) => toasts.show(e));
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
  async function check(rollback: boolean) {
    if (!status?.configured || busy) return;
    busy = true;
    message = '';
    try {
      const offer = await invoke<Offer | null>('update_check', { rollback });
      status = { ...status, offer };
      message = offer
        ? ''
        : rollback
          ? 'No previous version is available.'
          : 'You are running the latest version.';
      confirm = !!offer;
    } catch (e) {
      toasts.show(e);
    } finally {
      busy = false;
    }
  }
  async function install() {
    if (!status?.offer || busy) return;
    busy = true;
    progress = null;
    try {
      await invoke('update_install', { offerId: status.offer.id });
      confirm = false;
    } catch (e) {
      toasts.show(e);
    } finally {
      busy = false;
      progress = null;
    }
  }
</script>

<SettingsSection title="Application & extractor updates" label="Application updates"
  description="Update Resonance and its bundled extractors together. Resonance verifies the package and backs up your catalogue before installation.">
  {#if status?.currentVersion}<p class="text-sm text-zinc-400">Installed version {status.currentVersion}</p>{/if}
  {#if status && !status.configured}
    <p class="text-xs text-zinc-500">Signed updates are unavailable for this build.</p>
  {/if}
  <div class="flex flex-wrap gap-3">
    <button
      class="button-secondary"
      disabled={!status?.configured || busy}
      onclick={() => void check(false)}>Check for updates</button
    >
    <button
      class="button-secondary"
      disabled={!status?.configured || busy}
      onclick={() => void check(true)}>Check rollback</button
    >
    {#if status?.offer}<button
        class="button-secondary"
        disabled={busy}
        onclick={() => (confirm = true)}>Review {status.offer.version}</button
      >{/if}
  </div>
  {#if message}<p class="text-sm text-zinc-400" role="status">{message}</p>{/if}
</SettingsSection>
{#if confirm && status?.offer}
  <Drawer
    label="Application update"
    heading={`${status.offer.rollback ? 'Rollback' : 'Update'} Resonance ${status.offer.version}`}
    {busy}
    onclose={() => (confirm = false)}
  >
    <div class="min-h-0 space-y-5 overflow-y-auto px-5 pt-2 pb-5">
      <p class="text-sm text-zinc-400">
        Resonance will back up your catalogue and close to install the selected version and its
        bundled extractors.
      </p>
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
          onclick={() => (confirm = false)}>Cancel</button
        >
        <button class="button-primary" disabled={busy} onclick={() => void install()}
          >{busy ? 'Processing…' : 'Verify and install'}</button
        >
      </div>
    </div>
  </Drawer>
{/if}
