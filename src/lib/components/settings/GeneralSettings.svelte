<script lang="ts">
  import { save } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { Undo2 } from 'lucide-svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { player } from '$lib/playback/player.svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import AppUpdates from '$lib/components/AppUpdates.svelte';
  import { detectAppVersion, getUiPlatform } from '$lib/platform';


  const mobile = getUiPlatform() === 'mobile';
  let appVersion = $state<string>();
  onMount(() => { void detectAppVersion().then((version) => (appVersion = version)).catch(() => {}); });
  type Version = { Ok: string; Err?: never } | { Err: string; Ok?: never };
  let tools = $state<{ ytDlp?: Version; ffmpeg?: Version; newpipe: Version } | null>(null);
  let checking = $state(false);
  let exportingDiagnostics = $state(false);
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

  <SettingsSection title="Undo changes"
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
    <SettingsSection title="Application window" label="Window preferences">
      <SettingField label="Close behavior"
        description="Choose whether closing the window keeps playback running in the system tray or quits Resonance and stops playback.">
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
  <SettingsSection title="Track title language"
    description="Enter a language name such as English or Japanese. Enter “original” to use the catalogue title.">
    <datalist id="track-title-languages">
      {#each ['original', 'English', 'Indonesian', 'Japanese', 'Chinese', 'Korean', 'Arabic', 'Latin', 'unknown'] as language (language)}
        <option value={language}>{language === 'original' ? 'Catalogue title' : language}</option>
      {/each}
    </datalist>
    {#each [
      { label: 'Preferred language', description: 'Show a track title in this language when available.', key: 'titleLanguage' },
      { label: 'Fallback language', description: 'Try this language when the preferred title is unavailable.', key: 'titleFallbackLanguage' },
    ] as const as { label, description, key } (key)}
      <SettingField {label} {description}>
        {#snippet children(id, descriptionId)}
          <input
            {id}
            aria-describedby={descriptionId}
            class="field text-sm"
            list="track-title-languages"
            maxlength="60"
            value={preferences.value[key]}
            onchange={(event) => {
              preferences.update({ [key]: event.currentTarget.value });
              event.currentTarget.value = preferences.value[key];
            }}
          />
        {/snippet}
      </SettingField>
    {/each}
  </SettingsSection>
  <SettingsSection title="YouTube tools"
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

  <SettingsSection title="Audio playback" label="Audio preferences"
    description="Resonance plays through the default system audio device.">
    <SettingField label="Playback volume" description="Set the volume for streaming and offline playback. This also updates the player bar.">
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
  </SettingsSection>

  {#if !mobile}<AppUpdates />{/if}
  <SettingsSection
    title="About Resonance"
    description={appVersion ? `Resonance Music Player v${appVersion}` : 'Resonance Music Player'}
  />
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
