<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';

  interface Filters { minDuration: number; maxDuration: number }

  let minimum = $state<number>();
  let maximum = $state<number>();
  let saved = $state<Filters>();
  let saving = $state(false);
  let error = $state('');
  const changed = $derived(saved && (minimum !== saved.minDuration || maximum !== saved.maxDuration));
  const invalidRange = $derived(maximum !== undefined && minimum !== undefined && maximum !== 0 && maximum < minimum);

  async function load() {
    error = '';
    try {
      saved = await invoke<Filters>('subscription_filters');
      minimum = saved.minDuration;
      maximum = saved.maxDuration;
    } catch (cause) {
      error = String(cause);
    }
  }

  async function save() {
    if (saving || !changed || invalidRange || minimum === undefined || maximum === undefined) return;
    const settings = { minDuration: minimum, maxDuration: maximum };
    saving = true;
    try {
      await invoke('subscription_configure', { settings });
      saved = settings;
      toasts.show('Subscription filters saved.', 'info');
    } catch (cause) {
      toasts.show(cause);
    } finally {
      saving = false;
    }
  }

  onMount(() => { void load(); });
</script>

<SettingsSection title="Subscription News filters"
  description="Resonance checks subscribed channels daily while the app is running. Home shows uploads from the last 30 days. Video entries identified as Shorts or live streams are excluded.">
  {#if saved}
    <form class="space-y-4" onsubmit={(event) => { event.preventDefault(); void save(); }}>
      <SettingField label="Minimum duration (seconds)" description="Only show videos at least this long. Enter 0 to remove the minimum.">
        {#snippet children(id, descriptionId)}
          <input {id} aria-describedby={descriptionId} class="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2.5 text-sm text-zinc-100"
            type="number" min="0" max="4294967295" step="1" required bind:value={minimum} />
        {/snippet}
      </SettingField>
      <SettingField label="Maximum duration (seconds)" description="Enter 0 for no maximum.">
        {#snippet children(id, descriptionId)}
          <input {id} aria-describedby={descriptionId} class="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2.5 text-sm text-zinc-100"
            type="number" min="0" max="4294967295" step="1" required bind:value={maximum} />
        {/snippet}
      </SettingField>
      {#if invalidRange}
        <p role="status" class="text-sm text-amber-300">Maximum duration must be zero or at least the minimum duration.</p>
      {/if}
      <button type="submit" class="button-primary" disabled={!changed || invalidRange || saving}>Save filters</button>
    </form>
  {:else if error}
    <p role="status" class="text-sm text-amber-300">{error}</p>
    <button type="button" class="button-secondary" onclick={() => void load()}>Retry</button>
  {:else}
    <p role="status" class="text-sm text-zinc-400">Loading filters&hellip;</p>
  {/if}
</SettingsSection>
