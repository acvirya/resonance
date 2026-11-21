<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { metadataAi } from '$lib/services/metadata-ai';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataSettings } from '$lib/types/metadata-ai';

  let settings = $state<MetadataSettings>();
  let busy = $state(false);
  let error = $state('');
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

  function toggleAuto(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const enabled = input.checked;
    input.checked = settings?.configuration.autoExtract ?? false;
    void change(() => metadataAi.setAuto(enabled));
  }

  function toggleOverride(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const enabled = input.checked;
    input.checked = settings?.configuration.overrideYoutubeMusic ?? false;
    void change(() => metadataAi.setOverrideYoutubeMusic(enabled));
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
        onchange={toggleAuto}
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
        onchange={toggleOverride}
      />
      <span>
        <span class="block text-sm font-medium">Override YouTube Music metadata</span>
        <span class="block text-sm text-zinc-400">
          Also queues tracks with a YouTube Music title and artist. Approving a suggestion can
          replace both. Tracks with manual edits are skipped.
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
