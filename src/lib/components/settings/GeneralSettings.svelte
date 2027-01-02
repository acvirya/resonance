<script module lang="ts">
  type Version = { Ok: string; Err?: never } | { Err: string; Ok?: never };
  let tools = $state<{ ytDlp?: Version; ffmpeg?: Version; newpipe: Version } | null>(null);
  let checking = $state(false);
  let exportingDiagnostics = $state(false);
</script>

<script lang="ts">
  import { save } from '@tauri-apps/plugin-dialog';
  import { toasts } from '$lib/stores/toasts.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { Undo2 } from 'lucide-svelte';
  import { onMount } from 'svelte';
  import { normalizeTitleLanguage } from '$lib/services/track-titles';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { player } from '$lib/playback/player.svelte';
  import { MAX_BUFFER_KIB, MIN_BUFFER_KIB } from '$lib/playback/prebuffer';
  import { undo } from '$lib/stores/undo.svelte';
  import AutomaticDownloadSettings from '$lib/downloads/AutomaticDownloadSettings.svelte';
  import AppUpdates from '$lib/components/AppUpdates.svelte';
  import { getUiPlatform } from '$lib/platform';

  let languages = $state<string[]>([]);
  const buffer = $derived(preferences.value.prebuffer);

  function updateBuffer(key: 'minKiB' | 'maxKiB', input: HTMLInputElement) {
    if (!input.validity.valid) {
      input.value = String(buffer[key]);
      return;
    }
    preferences.update({ prebuffer: { ...buffer, [key]: input.valueAsNumber } });
  }
  const languageOptions = $derived.by(() => {
    const options = new Map([['original', 'Catalogue title']]);
    for (const name of [...languages, preferences.value.titleLanguage, preferences.value.titleFallbackLanguage]) {
      const value = normalizeTitleLanguage(name);
      if (value && !options.has(value)) {
        options.set(value, value === 'unknown' ? 'Unknown' : name.trim());
      }
    }
    return Array.from(options, ([value, label]) => ({ value, label }));
  });
  onMount(async () => {
    if (!isTauri()) return;
    try {
      languages = await invoke<string[]>('library_title_languages');
    } catch (error) {
      toasts.show(error);
    }
  });

  const mobile = getUiPlatform() === 'mobile';
  async function exportDiagnostics() {
    exportingDiagnostics = true;
    try {
      const path = await save({
        defaultPath: 'resonance-diagnostics.json',
        filters: [{ name: 'Diagnostics', extensions: ['json'] }],
      });
      if (!path) return;
      await invoke('diagnostics_export', { path });
      toasts.show('Diagnostics saved.', 'info');
    } catch (error) {
      toasts.show(error);
    } finally {
      exportingDiagnostics = false;
    }
  }
  let error = $state('');
  $effect(() => {
    if (error) toasts.show(error);
  });
  async function checkTools() {
    checking = true;
    error = '';
    try {
      tools = await invoke('online_status');
    } catch (e) {
      error = String(e);
    } finally {
      checking = false;
    }
  }
</script>

<SettingsSection target="playback" title="Audio playback" label="Audio preferences">
  <SettingField label="Playback volume" description="Uses the default system audio device.">
    {#snippet children(id, descriptionId)}
      <div class="flex items-center gap-3">
        <input
          {id}
          aria-describedby={descriptionId}
          type="range"
          min="0"
          max="100"
          step="1"
          value={player.volume}
          oninput={(event) => player.setVolume(Number(event.currentTarget.value))}
          class="settings-volume min-w-0 flex-1"
          style={`--volume: ${player.volume}%;`}
        />
        <output for={id} class="w-10 shrink-0 text-right font-mono text-xs text-zinc-400">{player.volume}%</output>
      </div>
    {/snippet}
  </SettingField>
  <SettingField label="Prebuffer size"
    description={buffer.mode === 'full'
      ? 'Once the current audio is complete, wait 10 to 12 seconds before preparing the entire next track. Keep it until playback or a queue change. Cache limits still apply.'
      : 'Prepare the next track near the end of playback. The lead time adapts to recent preparation times.'}>
    {#snippet children(id, descriptionId)}
      <SelectField {id} {descriptionId} label="Prebuffer size"
        options={[{ value: 'range', label: 'Range' }, { value: 'full', label: 'Full track' }]}
        value={buffer.mode}
        onchange={(value) => preferences.update({ prebuffer: { ...buffer, mode: value === 'full' ? 'full' : 'range' } })}
      />
    {/snippet}
  </SettingField>
  {#if buffer.mode === 'range'}
    <div class="grid grid-cols-2 gap-3">
      <label class="min-w-0 space-y-2 text-sm">
        <span>Minimum (KiB)</span>
        <input class="field w-full" type="number" required step="1" min={MIN_BUFFER_KIB}
          max={buffer.maxKiB} value={buffer.minKiB}
          onchange={(event) => updateBuffer('minKiB', event.currentTarget)} />
      </label>
      <label class="min-w-0 space-y-2 text-sm">
        <span>Maximum (KiB)</span>
        <input class="field w-full" type="number" required step="1" min={buffer.minKiB}
          max={MAX_BUFFER_KIB} value={buffer.maxKiB}
          onchange={(event) => updateBuffer('maxKiB', event.currentTarget)} />
      </label>
    </div>
  {/if}
</SettingsSection>

  <AutomaticDownloadSettings />
  <SettingsSection target="undo" summary={undo.latest?.label ?? "No recent changes"} title="Undo changes"
    description="Reverse up to 50 changes within 24 hours. Catalogue history survives a restart. Queue and settings history lasts for the session.">
    <button
      type="button"
      class="button-secondary max-w-full text-left"
      disabled={!undo.latest || undo.busy}
      onclick={() => void undo.undo()}
    >
      <Undo2 class="size-4 shrink-0" aria-hidden="true" />
      <span class="min-w-0 wrap-anywhere">{undo.latest ? `Undo ${undo.latest.label}` : 'Undo'}</span>
    </button>
  </SettingsSection>

  {#if !mobile}
    <SettingsSection target="window" title="Application window" label="Window preferences">
      <SettingField label="Close behavior"
        description="Keep playing in the tray or quit when you close the window.">
        {#snippet children(id, descriptionId)}
          <SelectField {id} {descriptionId}
            label="Close behavior"
            value={preferences.value.closeBehavior}
            options={[
              { value: 'tray', label: 'Hide to Tray' },
              { value: 'quit', label: 'Quit application' },
            ]}
            onchange={(value) => preferences.update({ closeBehavior: value as 'tray' | 'quit' })}
          />
        {/snippet}
      </SettingField>
    </SettingsSection>
  {/if}
  <SettingsSection target="language" title="Track title language"
    description="Choose from languages in your Collections. Catalogue title uses the saved title.">
    {#each [
      { label: 'Preferred language', description: 'Show a track title in this language when available.', key: 'titleLanguage' },
      { label: 'Fallback language', description: 'Try this language when the preferred title is unavailable.', key: 'titleFallbackLanguage' },
    ] as const as { label, description, key } (key)}
      <SettingField {label} {description}>
        {#snippet children(id, descriptionId)}
          <SelectField {id} {descriptionId} {label}
            options={languageOptions}
            value={preferences.value[key]}
            onchange={(value) => preferences.update({ [key]: value })}
          />
        {/snippet}
      </SettingField>
    {/each}
  </SettingsSection>

  <SettingsSection target="tools" summary="Check extractors or export diagnostics" title="YouTube tools"
    description="Check the bundled tools for search, playback, and downloads. Application updates also update these tools.">
    <div class="flex flex-wrap gap-2">
      <button onclick={() => void checkTools()} disabled={checking} class="button-secondary"
        >{checking ? 'Checking...' : 'Check online tools'}</button
      >
      <button
        class="button-secondary"
        disabled={exportingDiagnostics}
        onclick={() => void exportDiagnostics()}
        >{exportingDiagnostics ? 'Preparing diagnostics…' : 'Export diagnostics'}</button
      >
    </div>
    <p class="text-sm text-zinc-400">
      Diagnostics include tool versions, operation durations, and provider error categories for up
      to 256 operations from this session. They exclude track titles, search queries, and stream
      URLs.
    </p>
    {#if tools}
      {#each [['yt-dlp', tools.ytDlp], ['NewPipe', tools.newpipe], ['FFmpeg', tools.ffmpeg]] as [name, status]}
        {#if status}
          <p
            class="rounded-xl border border-zinc-800 bg-zinc-950/60 p-3 text-xs leading-relaxed break-words"
            class:text-rose-400={typeof status !== 'string' && !!status.Err}
          >
            <strong>{name}</strong>: {typeof status === 'string' ? status : (status.Ok ?? status.Err)}
          </p>
        {/if}
      {/each}
    {/if}
  </SettingsSection>



  <AppUpdates />

<style>
  .settings-volume {
    appearance: none;
    height: 44px;
    border: 0;
    border-radius: 99px;
    cursor: pointer;
    background: linear-gradient(to right, #34d399 var(--volume), #3f3f46 var(--volume)) center /
      100% 4px no-repeat;
  }
  .settings-volume::-webkit-slider-runnable-track {
    height: 4px;
    background: transparent;
  }
  .settings-volume::-webkit-slider-thumb {
    appearance: none;
    width: 14px;
    height: 14px;
    margin-top: -5px;
    border-radius: 50%;
    background: #fafafa;
  }
  .settings-volume::-moz-range-track {
    height: 4px;
    background: transparent;
  }
  .settings-volume::-moz-range-thumb {
    width: 14px;
    height: 14px;
    border: 0;
    border-radius: 50%;
    background: #fafafa;
  }
</style>
