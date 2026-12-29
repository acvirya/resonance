<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import Modal from '$lib/components/Modal.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type {
    AutomaticDownloadMode,
    AutomaticDownloadScope,
  } from './automatic-download';

  const descriptionId = $props.id();
  const options: { value: AutomaticDownloadMode; label: string }[] = [
    { value: 'off', label: 'Off' },
    { value: 'favorites', label: 'All Favorites' },
    { value: 'collections', label: 'All Collections' },
  ];
  let native = $state(false);
  let pending = $state<AutomaticDownloadScope>();
  onMount(() => (native = isTauri()));

  function save(mode: AutomaticDownloadMode) {
    try {
      preferences.setAutomaticDownload(mode);
      pending = undefined;
    } catch (error) {
      toasts.show(error);
    }
  }

  function select(value: string) {
    if (value === preferences.value.automaticDownload) return;
    if (value === 'off') save(value);
    else if (value === 'collections' || value === 'favorites') pending = value;
  }
</script>

{#if native}
  <SettingsSection target="downloads" title="Downloads">
    <SettingField label="Automatic downloads"
      description="Choose which tracks to keep available offline. The selected rule includes tracks you add later.">
      {#snippet children(id, descriptionId)}
        <SelectField {id} {descriptionId}
          label="Automatic downloads"
          {options}
          value={preferences.value.automaticDownload}
          onchange={select}
        />
      {/snippet}
    </SettingField>
  </SettingsSection>
{/if}

{#if pending}
  {@const scope = pending}
  <Modal
    title={scope === 'favorites'
      ? 'Automatically download all Favorites?'
      : 'Automatically download all Collections?'}
    {descriptionId}
    onclose={() => (pending = undefined)}
  >
    <div class="space-y-4">
      <p id={descriptionId} class="text-sm text-zinc-300">
        Resonance will queue missing audio for existing and future
        {scope === 'favorites' ? 'Favorites' : 'tracks in Collections'}. This can use significant
        bandwidth and disk space. Changing scope or turning this off removes automatic jobs that are
        still waiting and no longer match. Transfers in progress can finish.
      </p>
      <div class="flex flex-wrap justify-end gap-2">
        <button
          type="button"
          class="button-secondary"
          data-initial-focus
          onclick={() => (pending = undefined)}>Cancel</button
        >
        <button type="button" class="button-primary" onclick={() => save(scope)}>
          Confirm automatic downloads
        </button>
      </div>
    </div>
  </Modal>
{/if}
