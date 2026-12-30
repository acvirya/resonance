<script lang="ts">
  import { updates } from '$lib/stores/app-updates.svelte';
  import SettingsSection from './settings/SettingsSection.svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { detectAppVersion, getUiPlatform } from '$lib/platform';
  const mobile = getUiPlatform() === 'mobile';
  const canUpdate = $derived(!mobile || updates.android);
  const version = detectAppVersion();
  const platform = isTauri() ? invoke<string>('app_platform') : 'Web';
  const status = $derived(updates.status);
</script>

<SettingsSection target="updates" summary="Version and updates"
  title={mobile ? 'Application updates' : 'Application & extractor updates'}
  label="Application updates"
  description={!canUpdate ? undefined : updates.android
    ? 'Check for new beta releases. Download the APK from GitHub and confirm installation on your device.'
    : 'Update Resonance and its bundled extractors together. Resonance verifies the package and backs up your catalogue before installation.'}
>
  <dl class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-sm">
    <dt class="text-zinc-400">Version</dt>
    <dd class="select-text font-mono">{#await version}?{:then value}{value}{:catch}Unavailable{/await}</dd>
    <dt class="text-zinc-400">Platform</dt>
    <dd class="capitalize">{#await platform}?{:then value}{value}{:catch}Unavailable{/await}</dd>
    <dt class="text-zinc-400">License</dt><dd>GPL-3.0-or-later</dd>
  </dl>
  {#if updates.retry}
    <p class="text-sm text-zinc-400" role="status">Could not load update status.</p>
    <button class="button-secondary" onclick={() => updates.retry?.()}>Retry update status</button>
  {:else if canUpdate}
    {#if status && !status.configured}
      <p class="text-xs text-zinc-500">
        {updates.android ? 'Beta updates' : 'Signed updates'} are unavailable for this build.
      </p>
    {/if}
    <div class="flex flex-wrap gap-3">
      <button
        class="button-secondary"
        disabled={!status?.configured || updates.busy}
        onclick={() => void updates.check(false)}>Check for updates</button
      >
      {#if !updates.android}<button
          class="button-secondary"
          disabled={!status?.configured || updates.busy}
          onclick={() => void updates.check(true)}>Check rollback</button
        >{/if}
      {#if status?.offer}<button
          class="button-secondary"
          disabled={updates.busy}
          onclick={() => (updates.confirm = true)}>Review {status.offer.version}</button
        >{/if}
    </div>
    {#if updates.message}<p class="text-sm text-zinc-400" role="status">{updates.message}</p>{/if}
  {/if}
</SettingsSection>
