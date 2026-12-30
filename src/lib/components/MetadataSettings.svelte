<script module lang="ts">
  import type { MetadataSettings } from '$lib/types/metadata-ai';
  type ScanSetting = 'autoExtract' | 'overrideYoutubeMusic';
  let settings = $state<MetadataSettings>();
  let settingsRequest = 0;
  let busy = $state(false);
  let connecting = $state(false);
  let planWelcome = $state(false);
  let pendingScan = $state<ScanSetting>();
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { metadataAi, openChatGptUsage } from '$lib/services/metadata-ai';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataKey, OpenAiAuth } from '$lib/types/metadata-ai';
  import Modal from './Modal.svelte';
  import SelectField from './SelectField.svelte';
  import SettingBoolean from './settings/SettingBoolean.svelte';
  import SettingField from './settings/SettingField.svelte';
  import SettingsSection from './settings/SettingsSection.svelte';

  let error = $state('');
  const id = $props.id();
  const welcomeDescriptionId = `${id}-welcome`;
  const scanDescriptionId = `${id}-scan`;
  const native = isTauri();

  async function load() {
    const request = ++settingsRequest;
    error = '';
    try {
      const result = await metadataAi.settings();
      if (request === settingsRequest) settings = result;
    } catch (failure) {
      if (request === settingsRequest) error = String(failure);
    }
  }

  onMount(() => {
    if (native && !busy) void load();
  });

  async function change(write: () => Promise<void>) {
    if (busy) return;
    busy = true;
    // The module outlives each settings page, including its pending reads.
    settingsRequest++;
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

  function saveKey(event: SubmitEvent, provider: MetadataKey) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const value = String(new FormData(form).get('api-key') ?? '').trim();
    form.reset();
    if (value) void change(() => metadataAi.setKey(provider, value));
  }

  async function connectChatGpt() {
    if (busy) return;
    connecting = true;
    try {
      await change(async () => {
        planWelcome = await metadataAi.connectChatGpt();
      });
    } finally {
      connecting = false;
    }
  }

  function disconnectChatGpt() {
    void change(async () => {
      const warning = await metadataAi.disconnectChatGpt();
      if (warning) toasts.show(warning);
    });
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

{#snippet apiKey(provider: MetadataKey, name: string, saved: boolean)}
  <form class="min-w-0 space-y-3" autocomplete="off" onsubmit={(event) => saveKey(event, provider)}>
    <SettingField label={`${name} API key`}
      description={`Connect your ${name} account for extraction. Requests use that account’s allowance or balance. Resonance stores the key in your system credential store.`}>
      {#snippet children(id, descriptionId)}
        <input
          {id} aria-describedby={descriptionId}
          name="api-key"
          type="password"
          autocomplete="new-password"
          autocapitalize="none"
          spellcheck="false"
          maxlength="512"
          class="field text-sm"
          placeholder={saved ? 'Key saved' : 'Enter API key'}
          required
          disabled={busy}
        />
      {/snippet}
    </SettingField>
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={busy}>Save {name} key</button>
      {#if saved}
        <button
          type="button"
          class="button-secondary"
          disabled={busy}
          onclick={() => void change(() => metadataAi.setKey(provider, null))}
          >Remove {name} key</button
        >
      {/if}
    </div>
  </form>
{/snippet}

<SettingsSection target="ai-metadata-settings" summary="Automation, API keys and account connection" title="AI metadata"
  description="Extract track titles and artists from the linked YouTube video title and description using your selected model service.">
  {#if !native}
    <p class="text-sm text-zinc-400">AI metadata settings are available in the desktop app.</p>
  {:else if settings}
    {@const openAiAuth = settings.configuration.openAiAuth}
    <SettingBoolean kind="switch" label="Auto-extract metadata"
      description="Queue tracks in Collections that are missing a music title or artist. Review the results in Metadata Manager."
      checked={settings.configuration.autoExtract}
      disabled={busy}
      onchange={(event) => toggle(event, 'autoExtract')}
    />
    <SettingBoolean kind="checkbox" label="Override YouTube Music metadata"
      description="Include tracks that already have a YouTube Music title and artist when auto-extraction runs. Manual edits are preserved."
      checked={settings.configuration.overrideYoutubeMusic}
      disabled={busy || !settings.configuration.autoExtract}
      onchange={(event) => toggle(event, 'overrideYoutubeMusic')}
    />
    <SettingBoolean kind="switch" label="Auto-confirm extracted metadata"
      description="Apply new suggestions automatically when the track has no manual edits. Requests to replace manual edits still require review."
      checked={settings.configuration.autoConfirm}
      disabled={busy}
      onchange={(event) => void change(() => metadataAi.setAutoConfirm(event.currentTarget.checked))}
    />
    {@render apiKey('openRouter', 'OpenRouter', settings.openRouterKeySaved)}
    <div class="space-y-4 border-t border-zinc-800 pt-5">
      <SettingField label="OpenAI connection"
        description="Use an OpenAI API key or a ChatGPT sign-in to authenticate OpenAI metadata requests.">
        {#snippet children(id, descriptionId)}
          <SelectField
            {id}
            {descriptionId}
            value={openAiAuth}
            label="OpenAI connection"
            disabled={busy}
            options={[
              { value: 'apiKey', label: 'API key' },
              { value: 'chatGpt', label: 'ChatGPT sign-in' },
            ]}
            onchange={(auth) => {
              if (auth !== settings?.configuration.openAiAuth)
                void change(() => metadataAi.setOpenAiAuth(auth as OpenAiAuth));
            }}
          />
        {/snippet}
      </SettingField>
      {#if openAiAuth === 'apiKey'}
        {@render apiKey('openAi', 'OpenAI', settings.openAiKeySaved)}
      {:else}
        <p class="text-sm text-zinc-400">Eligible extraction uses your ChatGPT plan allowance.</p>
        {#if settings.chatGpt.connected}
          <p class="text-sm wrap-anywhere">
            {settings.chatGpt.email
              ? `Signed in as ${settings.chatGpt.email}`
              : 'Signed in to ChatGPT'}
          </p>
        {/if}
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            class="button-secondary"
            disabled={busy}
            onclick={() => void connectChatGpt()}
            >{settings.chatGpt.connected ? 'Reconnect ChatGPT' : 'Continue with ChatGPT'}</button
          >
          {#if settings.chatGpt.connected}
            <button
              type="button"
              class="button-secondary"
              disabled={busy}
              onclick={disconnectChatGpt}
            >
              Disconnect ChatGPT
            </button>
            <button type="button" class="text-sm underline" onclick={openChatGptUsage}>
              Manage usage
            </button>
          {/if}
        </div>
        {#if connecting}
          <p role="status" class="text-sm text-zinc-400">Complete sign-in in your browser.</p>
        {/if}
      {/if}
    </div>
  {:else if !error}
    <p role="status" class="text-sm text-zinc-400">Loading AI metadata settings…</p>
  {/if}
  {#if settings?.credentialError || error}
    <p role="status" class="text-sm text-amber-300">{error || settings?.credentialError}</p>
    {#if error}
      <button type="button" class="button-secondary" disabled={busy} onclick={() => void load()}>
        Reload AI settings
      </button>
    {/if}
  {/if}
</SettingsSection>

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
        Eligible tracks removed from the queue can be queued again. Processing the queue uses the allowance
        or credits of your selected model service.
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

{#if planWelcome}
  <Modal
    title="You’re using your ChatGPT plan"
    descriptionId={welcomeDescriptionId}
    onclose={() => (planWelcome = false)}
  >
    <div class="space-y-4">
      <p id={welcomeDescriptionId} class="text-sm text-zinc-300">
        Eligible OpenAI extraction uses your ChatGPT plan when you select an OpenAI model.
      </p>
      <div class="flex flex-wrap items-center justify-end gap-3">
        <button type="button" class="text-sm underline" onclick={openChatGptUsage}>
          Manage usage
        </button>
        <button
          type="button"
          class="button-primary"
          data-initial-focus
          onclick={() => (planWelcome = false)}
        >
          Got it
        </button>
      </div>
    </div>
  </Modal>
{/if}
