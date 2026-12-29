<script lang="ts">
  import { updates } from '$lib/stores/app-updates.svelte';
  import SettingsSection from './settings/SettingsSection.svelte';
  let { about = false }: { about?: boolean } = $props();
  const status = $derived(updates.status);
</script>

<SettingsSection target="updates" summary={about ? undefined : "Check for updates or roll back"}
  title={updates.android ? 'Application updates' : 'Application & extractor updates'}
  label="Application updates"
  description={updates.android
    ? 'Check for new beta releases. Download the APK from GitHub and confirm installation on your device.'
    : 'Update Resonance and its bundled extractors together. Resonance verifies the package and backs up your catalogue before installation.'}
>
  {#if !about && status?.currentVersion}<p class="text-sm text-zinc-400">
      Installed version {status.currentVersion}
    </p>{/if}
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
    {#if !about && !updates.android}<button
        class="button-secondary"
        disabled={!status?.configured || updates.busy}
        onclick={() => void updates.check(true)}>Check rollback</button
      >{/if}
    {#if status?.offer}<button
        class="button-secondary"
        disabled={updates.busy}
        onclick={() => (updates.confirm = true)}>{about && !status.offer.rollback ? 'Update' : 'Review'} {status.offer.version}</button
      >{/if}
  </div>
  {#if updates.message}<p class="text-sm text-zinc-400" role="status">{updates.message}</p>{/if}
</SettingsSection>
