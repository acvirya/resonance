<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { metadataAi } from '$lib/services/metadata-ai';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataSettings } from '$lib/types/metadata-ai';
  import Modal from './Modal.svelte';

  type ScanSetting = 'autoExtract' | 'overrideYoutubeMusic';
  let settings = $state<MetadataSettings>();
  let busy = $state(false);
  let error = $state('');
  let pendingScan = $state<ScanSetting>();
  const scanDescriptionId = $props.id();
  const native = isTauri();

  async function load() {
    settings = await metadataAi.settings();
  }

  onMount(() => {
    if (native) void load().catch((failure) => (error = String(failure)));
  });

  async function change(write: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      await write();
      await load();
    } catch (failure) {
      error = String(failure);
      toasts.show(error);
    } finally {
      busy = false;
    }
  }

  function saveKey(event: SubmitEvent) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const value = String(new FormData(form).get('api-key') ?? '').trim();
    form.reset();
    if (value) void change(() => metadataAi.setKey('openRouter', value));
  }

  function writeScanSetting(setting: ScanSetting, enabled: boolean) {
    return setting === 'autoExtract'
      ? metadataAi.setAuto(enabled)
      : metadataAi.setOverrideYoutubeMusic(enabled);
  }

  function toggle(event: Event, setting: ScanSetting) {
    const input = event.currentTarget as HTMLInputElement;
    const enabled = input.checked;
    input.checked = settings?.configuration[setting] ?? false;
    if (busy || pendingScan) return;
    if (enabled) pendingScan = setting;
    else void change(() => writeScanSetting(setting, false));
  }

  async function confirmScan() {
    const setting = pendingScan;
    if (!setting || busy) return;
    await change(() => writeScanSetting(setting, true));
    pendingScan = undefined;
  }
</script>

<section class="panel space-y-4" aria-labelledby="metadata-settings-title">
  <h2 id="metadata-settings-title" class="text-lg font-semibold">AI metadata</h2>
  {#if !native}
    <p class="text-sm text-zinc-400">AI metadata settings are available in the desktop app.</p>
  {:else if settings}
    <label class="flex items-start gap-3">
      <input
        type="checkbox"
        class="mt-1 size-4 accent-emerald-400"
        checked={settings.configuration.autoExtract}
        disabled={busy}
        onchange={(event) => toggle(event, 'autoExtract')}
      />
      <span>
        <span class="block text-sm font-medium">Auto-extract metadata</span>
        <span class="block text-sm text-zinc-400">
          Queues Collections tracks that are missing a music title or artist. Review the results in
          Metadata Manager.
        </span>
      </span>
    </label>
    <label class="flex items-start gap-3">
      <input
        type="checkbox"
        class="mt-1 size-4 accent-emerald-400"
        checked={settings.configuration.overrideYoutubeMusic}
        disabled={busy || !settings.configuration.autoExtract}
        onchange={(event) => toggle(event, 'overrideYoutubeMusic')}
      />
      <span>
        <span class="block text-sm font-medium">Override YouTube Music metadata</span>
        <span class="block text-sm text-zinc-400">
          Also queues tracks with a YouTube Music title and artist. Tracks with manual edits are
          skipped.
        </span>
      </span>
    </label>
    <p class="text-sm text-zinc-400">
      OpenRouter receives the title and description of the linked YouTube video. The API key is
      stored in the operating system’s credential store.
    </p>
    <form class="min-w-0 space-y-2" autocomplete="off" onsubmit={saveKey}>
      <label class="block text-sm font-medium" for="metadata-key-openRouter">
        OpenRouter API key
      </label>
      <input
        id="metadata-key-openRouter"
        name="api-key"
        type="password"
        autocomplete="new-password"
        autocapitalize="none"
        spellcheck="false"
        maxlength="512"
        class="field text-sm"
        placeholder={settings.openRouterKeySaved ? 'Key saved' : 'Enter API key'}
        required
        disabled={busy}
      />
      <div class="flex flex-wrap gap-2">
        <button class="button-secondary" disabled={busy}>Save OpenRouter key</button>
        {#if settings.openRouterKeySaved}
          <button
            type="button"
            class="button-secondary"
            disabled={busy}
            onclick={() => void change(() => metadataAi.setKey('openRouter', null))}
            >Remove OpenRouter key</button
          >
        {/if}
      </div>
    </form>
  {:else if !error}
    <p role="status" class="text-sm text-zinc-400">Loading AI metadata settings…</p>
  {/if}
  {#if settings?.credentialError || error}
    <p role="status" class="text-sm text-amber-300">{error || settings?.credentialError}</p>
  {/if}
</section>

{#if pendingScan}
  <Modal
    title="Scan Collections for metadata?"
    descriptionId={scanDescriptionId}
    {busy}
    onclose={() => (pendingScan = undefined)}
  >
    <div class="space-y-4">
      <p id={scanDescriptionId} class="text-sm text-zinc-300">
        Resonance will scan all of Collections and queue eligible tracks.
        {pendingScan === 'overrideYoutubeMusic' || settings?.configuration.overrideYoutubeMusic
          ? 'This includes tracks that already have a YouTube Music title and artist.'
          : 'This includes tracks missing a music title or artist.'}
        Eligible tracks removed from the queue can be queued again.
        Processing the queue can use OpenRouter credits.
      </p>
      <div class="flex flex-wrap justify-end gap-2">
        <button
          type="button"
          class="button-secondary"
          data-initial-focus
          disabled={busy}
          onclick={() => (pendingScan = undefined)}>Cancel</button
        >
        <button
          type="button"
          class="button-primary"
          disabled={busy}
          onclick={() => void confirmScan()}>Enable and scan</button
        >
      </div>
    </div>
  </Modal>
{/if}
