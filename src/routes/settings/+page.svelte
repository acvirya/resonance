<script lang="ts">
  import PageHeader from '$lib/components/PageHeader.svelte';
  import MetadataSettings from '$lib/components/MetadataSettings.svelte';
  import AutomaticDownloadSettings from '$lib/downloads/AutomaticDownloadSettings.svelte';
  import { onMount } from 'svelte';
  import SyncSettings from '$lib/catalogue-sync/SyncSettings.svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { toasts } from '$lib/stores/toasts.svelte';
  import StorageUsage from '$lib/components/StorageUsage.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import SettingBoolean from '$lib/components/settings/SettingBoolean.svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import type { SortField, SortOrder } from '$lib/services/catalogue-query';
  import { Trash2, LoaderCircle, Undo2 } from 'lucide-svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { player } from '$lib/playback/player.svelte';
  import { open, save } from '@tauri-apps/plugin-dialog';
  import { undo } from '$lib/stores/undo.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { refreshCatalogue } from '$lib/services/catalogue';
  import { listen } from '@tauri-apps/api/event';
  import Drawer from '$lib/components/Drawer.svelte';
  import AppUpdates from '$lib/components/AppUpdates.svelte';
  import { detectAppVersion, getUiPlatform } from '$lib/platform';
  import RecommendationSettings from '$lib/recommendation/RecommendationSettings.svelte';
  import EventsLog from '$lib/events/EventsLog.svelte';
  import ErrorLog from '$lib/components/settings/ErrorLog.svelte';
  import { eventHistory } from '$lib/events/history';

  const mobile = getUiPlatform() === 'mobile';
  let appVersion = $state<string>();
  let tab = $state<'general' | 'recommendation' | 'events' | 'errors' | 'sync'>('general');
  type RestorePreview = {
    tracks: number;
    playlists: number;
    favorites: number;
    metadataEdits: number;
    added: number;
    updated: number;
    digest: string;
  };
  let restore = $state<{ path: string; preview: RestorePreview } | null>(null);
  let localBackups = $state<
    { name: string; path: string; created: number; bytes: number; kind: string }[]
  >([]);
  let selectedBackup = $state('');
  async function loadBackups() {
    try {
      localBackups = await invoke('catalogue_backups');
    } catch (error) {
      toasts.show(error);
    }
  }
  onMount(() => {
    if (isTauri()) void loadBackups();
    void detectAppVersion()
      .then((version) => (appVersion = version))
      .catch(() => {});
  });
  async function previewRestore(path: string) {
    const preview = await invoke<RestorePreview>('catalogue_preview', { path });
    restore = { path, preview };
  }
  async function confirmRestore() {
    if (!restore || catalogueBusy) return;
    catalogueBusy = true;
    try {
      const summary = await invoke<{ tracks: number; playlists: number }>('catalogue_import', {
        path: restore.path,
        expectedDigest: restore.preview.digest,
      });
      restore = null;
      toasts.show(
        `Catalogue restored (${summary.tracks} tracks, ${summary.playlists} playlists).`,
        'info',
      );
      await Promise.all([
        undo.refresh(),
        loadBackups(),
        refreshCatalogue().catch((error) =>
          toasts.show(`Could not refresh the restored catalogue: ${String(error)}`),
        ),
      ]);
      void downloads.scanAutomatic().catch((error) => toasts.show(error));
    } catch (error) {
      toasts.show(error);
    } finally {
      catalogueBusy = false;
    }
  }
  let auditId = $state<string | null>(null);
  let auditProgress = $state<{
    checked: number;
    total: number;
    bytes: number;
    phase: string;
  } | null>(null);
  let cancellingAudit = $state(false);
  let catalogueBusy = $state(false);
  let exportingSnapshot = $state(false);
  let audit = $state<{
    checked: number;
    missing: number;
    corrupt: number;
    manifests: number;
    covers: number;
    recovered: number;
    incomplete: number;
    repaired: boolean;
    cancelled?: boolean;
    skipped?: number;
  } | null>(null);
  async function backup(action: 'export' | 'import') {
    if (catalogueBusy) return;
    catalogueBusy = true;
    try {
      const filters = [{ name: 'Resonance catalogue', extensions: ['json'] }];
      const path =
        action === 'export'
          ? await save({ defaultPath: 'resonance-catalogue.json', filters })
          : await open({ multiple: false, directory: false, filters });
      if (!path || Array.isArray(path)) return;
      if (action === 'import') {
        await previewRestore(path);
        return;
      }
      const summary = await invoke<{ tracks: number; playlists: number }>('catalogue_export', {
        path,
      });
      toasts.show(
        `Backup saved (${summary.tracks} tracks, ${summary.playlists} playlists).`,
        'info',
      );
    } catch (error) {
      toasts.show(error);
    } finally {
      catalogueBusy = false;
    }
  }

  async function exportSnapshot(kind: 'events' | 'characteristics') {
    if (exportingSnapshot) return;
    exportingSnapshot = true;
    const events = kind === 'events';
    const label = events ? 'Listening history' : 'Track characteristics';
    try {
      const path = await save({
        defaultPath: events ? 'resonance-events.sqlite' : 'resonance-characteristics.sqlite',
        filters: [{ name: label, extensions: ['sqlite'] }],
      });
      if (!path) return;
      if (events) await eventHistory.flush();
      await invoke(events ? 'events_export' : 'recommendation_export', { path });
      toasts.show(`${label} exported.`, 'info');
    } catch (error) {
      toasts.show(error);
    } finally {
      exportingSnapshot = false;
    }
  }
  async function checkStorage(repair: boolean) {
    if (catalogueBusy) return;
    catalogueBusy = true;
    const jobId = crypto.randomUUID();
    auditId = jobId;
    auditProgress = { checked: 0, total: 0, bytes: 0, phase: 'scanning' };
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<{ jobId: string; progress: NonNullable<typeof auditProgress> }>(
        'catalogue-audit-progress',
        ({ payload }) => {
          if (payload.jobId === auditId) auditProgress = payload.progress;
        },
      );
      audit = await invoke('catalogue_audit', { repair, jobId });
      if (repair) {
        await undo.refresh();
        await refreshCatalogue();
      }
    } catch (error) {
      toasts.show(error);
    } finally {
      unlisten?.();
      auditId = null;
      cancellingAudit = false;
      catalogueBusy = false;
    }
  }
  async function cancelAudit() {
    if (!auditId || cancellingAudit) return;
    cancellingAudit = true;
    try {
      await invoke('cancel_catalogue_audit', { jobId: auditId });
    } catch (error) {
      cancellingAudit = false;
      toasts.show(error);
    }
  }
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
  onMount(() => {
    if (isTauri()) void preferences.refreshCacheStatus().catch((error) => toasts.show(error));
  });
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

<div class="page-content">
  <PageHeader title="Settings">
    {#if isTauri()}
      <div class="flex flex-wrap gap-2" aria-label="Settings sections">
        <button class={tab === 'general' ? 'button-primary' : 'button-secondary'}
          aria-pressed={tab === 'general'} onclick={() => tab = 'general'}>General</button>
        <button class={tab === 'sync' ? 'button-primary' : 'button-secondary'}
          aria-pressed={tab === 'sync'} onclick={() => tab = 'sync'}>Sync</button>
        <button class={tab === 'recommendation' ? 'button-primary' : 'button-secondary'}
          aria-pressed={tab === 'recommendation'} onclick={() => tab = 'recommendation'}>Recommendation System</button>
        <button class={tab === 'events' ? 'button-primary' : 'button-secondary'}
          aria-pressed={tab === 'events'} onclick={() => tab = 'events'}>Events Log</button>
        <button class={tab === 'errors' ? 'button-primary' : 'button-secondary'}
          aria-pressed={tab === 'errors'} onclick={() => tab = 'errors'}>Error Log</button>
      </div>
    {/if}
  </PageHeader>
  {#if tab === 'sync'}
    <SyncSettings />
  {:else if tab === 'recommendation'}
    <RecommendationSettings />
  {:else if tab === 'events'}
    <EventsLog />
  {:else if tab === 'errors'}
    <ErrorLog />
  {:else}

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
  <SettingsSection title="Collection sorting" label="Collection preferences">
    <SettingField label="Sort tracks" description="Choose which property determines the order of tracks in Collections.">
      {#snippet children(id, descriptionId)}
        <SelectField
          {id} {descriptionId}
          label="Sort tracks"
          value={preferences.value.sortField}
          options={[
            { value: 'title', label: 'Title' },
            { value: 'artist', label: 'Artist' },
            { value: 'album', label: 'Album' },
            { value: 'duration', label: 'Duration' },
          ]}
          onchange={(value) => preferences.update({ sortField: value as SortField })}
        />
      {/snippet}
    </SettingField>
    <SettingField label="Sort direction" description="List tracks in ascending or descending order using the selected property.">
      {#snippet children(id, descriptionId)}
        <SelectField
          {id} {descriptionId}
          label="Sort direction"
          value={preferences.value.sortOrder}
          options={[
            { value: 'asc', label: 'Ascending' },
            { value: 'desc', label: 'Descending' },
          ]}
          onchange={(value) => preferences.update({ sortOrder: value as SortOrder })}
        />
      {/snippet}
    </SettingField>
  </SettingsSection>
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
  <MetadataSettings />

  <SettingsSection title="Music storage" label="Managed music storage"
    description="Resonance keeps downloaded tracks in managed storage for offline playback. Clearing the cache preserves these downloads.">
    <p class="text-xs text-zinc-500">
      Favoriting, adding to a playlist, or downloading a track also adds it to Collections. Removing
      a track from Collections removes it from Favorites and playlists and clears its downloads,
      cache, and artwork. You can edit track metadata without modifying the audio file.
    </p>
  </SettingsSection>
  <SettingsSection title="Catalogue backup & recovery" label="Catalogue backup and recovery"
    description="Back up Collections, favorites, metadata edits, and ordered playlists as JSON. Import merges by YouTube ID using matching metadata and playlists from the backup, while preserving other tracks and local downloads.">
    <div class="flex flex-wrap gap-2">
      <button
        class="button-secondary"
        disabled={catalogueBusy}
        onclick={() => void backup('export')}>Export catalogue</button
      >
      <button
        class="button-secondary"
        disabled={catalogueBusy}
        onclick={() => void backup('import')}>Import catalogue</button
      >
    </div>
    <p class="text-xs leading-relaxed text-zinc-500">
      Resonance saves a backup every 24 hours while running and keeps the last 7. It also keeps up
      to 3 backups each from before restores, updates, and database migrations. Export a copy to
      save it outside this device.
    </p>
    {#if localBackups.length}
      <SettingField label="Automatic backup" description="Choose a local backup to preview the catalogue changes before restoring it.">
        {#snippet children(id, descriptionId)}
          <SelectField
            {id} {descriptionId}
            label="Automatic backup"
            value={selectedBackup}
            onchange={(value) => (selectedBackup = value)}
            options={[
              { value: '', label: 'Choose a backup' },
              ...localBackups
                .filter((b) => b.name.endsWith('.json'))
                .map((b) => ({
                  value: b.path,
                  label: `${new Date(b.created * 1000).toLocaleString('en-US')} · ${b.kind}`,
                })),
            ]}
          />
        {/snippet}
      </SettingField>
      <button
        class="button-secondary"
        disabled={!selectedBackup || catalogueBusy}
        onclick={() => void previewRestore(selectedBackup).catch((error) => toasts.show(error))}
        >Preview restore</button
      >
    {/if}
  </SettingsSection>
  <SettingsSection title="Data snapshots" label="Data snapshots"
    description="Save listening history or extracted audio characteristics as separate SQLite files for analysis. These exports contain no audio.">
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={exportingSnapshot}
        onclick={() => void exportSnapshot('events')}>Export listening history</button>
      <button class="button-secondary" disabled={exportingSnapshot}
        onclick={() => void exportSnapshot('characteristics')}>Export track characteristics</button>
    </div>
    {#if exportingSnapshot}
      <p role="status" class="text-xs text-emerald-400">Exporting data…</p>
    {/if}
  </SettingsSection>
  <SettingsSection title="Storage integrity" label="Storage consistency"
    description="Check the database, manifests, file sizes, and audio hashes. Repair recovers valid assets and flags missing or corrupt downloads for replacement while keeping Collections, favorites, and playlists.">
    <div class="flex flex-wrap gap-2">
      <button
        class="button-secondary"
        disabled={catalogueBusy}
        onclick={() => void checkStorage(false)}>Check storage</button
      >
      <button
        class="button-secondary"
        disabled={catalogueBusy || !audit || (audit.repaired && !audit.cancelled)}
        onclick={() => void checkStorage(true)}>Repair storage</button
      >
      {#if auditId}<button
          class="button-secondary"
          disabled={cancellingAudit}
          onclick={() => void cancelAudit()}
          aria-label="Cancel storage audit">{cancellingAudit ? 'Cancelling…' : 'Cancel'}</button
        >{/if}
    </div>
    {#if auditId && auditProgress}
      <div class="space-y-2" role="status" aria-label="Storage audit progress">
        <progress
          class="w-full accent-emerald-400"
          max={Math.max(1, auditProgress.total)}
          value={auditProgress.checked}
        ></progress>
        <p class="text-xs text-emerald-400">
          {auditProgress.checked} / {auditProgress.total} assets · {(
            auditProgress.bytes /
            1024 ** 2
          ).toFixed(1)} MB checked
        </p>
      </div>
    {:else if catalogueBusy}<p role="status" class="text-xs text-emerald-400">
        Processing catalogue and storage…
      </p>{/if}
    {#if audit}
      <div
        role="status"
        class="space-y-2 rounded-xl border border-zinc-800 p-3 text-sm text-zinc-400"
      >
        <p class="font-medium text-zinc-200">
          {audit.cancelled
            ? 'Storage check cancelled'
            : audit.repaired
              ? 'Storage repair complete'
              : 'Storage check complete'} · {audit.checked} assets checked
        </p>
        <p>
          {audit.missing} missing · {audit.corrupt} corrupt · {audit.manifests} manifests need repair
        </p>
        <p>
          {audit.covers} missing covers · {audit.recovered} recoverable assets · {audit.incomplete} incomplete
          files or folders
        </p>
        {#if audit.skipped}<p>
            {audit.skipped} assets changed or are in use. Run the check again to validate them.
          </p>{/if}
        <p class="text-xs">
          Repairs are saved and can be undone in small batches. Cancelling keeps completed batches.
          Restart interrupted transfers from Downloads.
        </p>
      </div>
    {/if}
  </SettingsSection>
  <AutomaticDownloadSettings />
  <SettingsSection title="Online audio cache">
    <SettingBoolean kind="switch" label="Enable online audio cache"
      description="Reuse streamed audio to save time and bandwidth. When either limit is reached, the least recently used tracks are removed first."
      checked={preferences.value.cacheEnabled}
      onchange={(e) => preferences.update({ cacheEnabled: e.currentTarget.checked })}
    />
    <SettingField label="Cached track limit" description="Keep up to 500 streamed tracks by default. Use 0 to remove the track-count limit.">
      {#snippet children(id, descriptionId)}
        <input
          {id}
          aria-describedby={descriptionId}
          class="field"
          type="number"
          min="0"
          step="1"
          value={preferences.value.cacheLimit}
          onchange={(e) => {
            try {
              preferences.update({ cacheLimit: e.currentTarget.valueAsNumber });
            } catch (error) {
              toasts.show(error);
              e.currentTarget.value = String(preferences.value.cacheLimit);
            }
          }}
        />
      {/snippet}
    </SettingField>
    <SettingField label="Cache size limit in GB" description="Use up to 5 GB (1 GB = 1,024³ bytes) by default. Use 0 to remove the size limit.">
      {#snippet children(id, descriptionId)}
        <input
          {id}
          aria-describedby={descriptionId}
          class="field"
          type="number"
          min="0"
          max="1024"
          step="0.1"
          value={preferences.value.cacheGB}
          onchange={(e) => {
            try {
              preferences.update({ cacheGB: e.currentTarget.valueAsNumber });
            } catch (error) {
              toasts.show(error);
              e.currentTarget.value = String(preferences.value.cacheGB);
            }
          }}
        />
      {/snippet}
    </SettingField>
    {#if preferences.cacheStatus}<p class="text-xs text-zinc-400" role="status">
        {preferences.cacheStatus.tracks} tracks cached &middot; {(
          preferences.cacheStatus.bytes /
          1024 /
          1024
        ).toFixed(1)} MB
      </p>{/if}
    <StorageUsage />
    <div class="space-y-2">
      <p class="text-sm text-zinc-400">Clearing permanently removes cached audio and keeps your downloads.</p>
      <button
        class="button-secondary inline-flex items-center gap-2"
        aria-label="Clear audio cache"
        aria-busy={preferences.clearingCache}
        disabled={preferences.clearingCache}
        onclick={() => void preferences.clearCache().catch((error) => toasts.show(error))}
      >
        {#if preferences.clearingCache}
          <LoaderCircle class="h-4 w-4 animate-spin" />
        {:else}
          <Trash2 class="h-4 w-4" />
        {/if}
        {preferences.clearingCache ? 'Clearing…' : 'Clear cache'}
      </button>
    </div>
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
  {/if}
</div>

{#if restore}
  <Drawer
    label="Restore catalogue"
    heading="Restore preview"
    busy={catalogueBusy}
    onclose={() => (restore = null)}
  >
    <div class="min-h-0 space-y-5 overflow-y-auto px-5 pt-2 pb-5">
      <p class="text-sm text-zinc-400">
        Restoring merges the backup with the current catalogue. The backup takes precedence for
        matching metadata, favorites, and playlists. Audio is excluded. You can undo the restore.
      </p>
      <dl class="grid grid-cols-2 gap-4 text-sm">
        {#each [['Collections', restore.preview.tracks], ['Playlists', restore.preview.playlists], ['Favorites', restore.preview.favorites], ['Metadata edits', restore.preview.metadataEdits], ['New tracks', restore.preview.added], ['Updated tracks', restore.preview.updated]] as [label, count]}
          <div class="rounded-xl border border-zinc-800 p-3">
            <dt class="text-zinc-400">{label}</dt>
            <dd class="mt-1 text-lg font-semibold">{count}</dd>
          </div>
        {/each}
      </dl>
      <p class="text-xs text-zinc-400">The current catalogue is backed up before restoring.</p>
      <div class="flex flex-wrap gap-3">
        <button
          class="button-secondary"
          data-drawer-focus
          disabled={catalogueBusy}
          onclick={() => (restore = null)}>Cancel</button
        >
        <button
          class="button-primary"
          disabled={catalogueBusy}
          onclick={() => void confirmRestore()}
          >{catalogueBusy ? 'Restoring…' : 'Confirm restore'}</button
        >
      </div>
    </div>
  </Drawer>
{/if}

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
