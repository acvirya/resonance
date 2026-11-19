<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { metadataAi } from '$lib/services/metadata-ai';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataKey, MetadataSettings } from '$lib/types/metadata-ai';

  const providers = [
    { id: 'tavily', name: 'Tavily', state: 'tavilyKeySaved' },
    { id: 'openRouter', name: 'OpenRouter', state: 'openRouterKeySaved' },
  ] as const;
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

  function saveKey(event: SubmitEvent, provider: MetadataKey) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const value = String(new FormData(form).get('api-key') ?? '').trim();
    form.reset();
    if (value) void change(() => metadataAi.setKey(provider, value));
  }

  function toggleAuto(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const enabled = input.checked;
    input.checked = settings?.configuration.autoExtract ?? false;
    void change(() => metadataAi.setAuto(enabled));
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
          Queues new and existing Collections tracks, including tracks with YouTube Music metadata.
          Requests use your Tavily and OpenRouter accounts. Approve suggestions in Metadata Manager.
        </span>
      </span>
    </label>
    <p class="text-sm text-zinc-400">
      Extraction sends the source video details to Tavily and matching search excerpts to
      OpenRouter. API keys are kept in the operating system’s credential store.
    </p>
    <div class="grid gap-4 lg:grid-cols-2">
      {#each providers as provider (provider.id)}
        <form
          class="min-w-0 space-y-2"
          autocomplete="off"
          onsubmit={(event) => saveKey(event, provider.id)}
        >
          <label class="block text-sm font-medium" for={`metadata-key-${provider.id}`}>
            {provider.name} API key
          </label>
          <input
            id={`metadata-key-${provider.id}`}
            name="api-key"
            type="password"
            autocomplete="new-password"
            autocapitalize="none"
            spellcheck="false"
            maxlength="512"
            class="field text-sm"
            placeholder={settings[provider.state] ? 'Key saved' : 'Enter API key'}
            required
            disabled={busy}
          />
          <div class="flex flex-wrap gap-2">
            <button class="button-secondary" disabled={busy}>Save {provider.name} key</button>
            {#if settings[provider.state]}
              <button
                type="button"
                class="button-secondary"
                disabled={busy}
                onclick={() => void change(() => metadataAi.setKey(provider.id, null))}
                >Remove {provider.name} key</button
              >
            {/if}
          </div>
        </form>
      {/each}
    </div>
  {:else if !error}
    <p role="status" class="text-sm text-zinc-400">Loading AI metadata settings…</p>
  {/if}
  {#if settings?.credentialError || error}
    <p role="status" class="text-sm text-amber-300">{error || settings?.credentialError}</p>
  {/if}
</section>
