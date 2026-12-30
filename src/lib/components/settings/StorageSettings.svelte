<script module lang="ts">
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
</script>

<script lang="ts">
  import { open, save } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import DataLocation from './DataLocation.svelte';
  import SyncSettings from '$lib/catalogue-sync/SyncSettings.svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { toasts } from '$lib/stores/toasts.svelte';
  import StorageUsage from '$lib/components/StorageUsage.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import SettingBoolean from '$lib/components/settings/SettingBoolean.svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { Trash2, LoaderCircle } from 'lucide-svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { undo } from '$lib/stores/undo.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { refreshCatalogue } from '$lib/services/catalogue';
  import { releaseListener } from '$lib/services/subscribe-with-retry';
  import { recordError } from '$lib/services/error-log';
  import { listen } from '@tauri-apps/api/event';
  import Drawer from '$lib/components/Drawer.svelte';
  import { eventHistory } from '$lib/events/history';

  let localBackups = $state<
    { name: string; path: string; created: number; bytes: number; kind: string }[]
  >([]);
  let selectedBackup = $state('');
  async function loadBackups() {
    try {
      const backups = await invoke<typeof localBackups>('catalogue_backups');
      localBackups = backups.filter((backup) => backup.name.endsWith('.json'));
      if (!localBackups.some((backup) => backup.path === selectedBackup)) selectedBackup = '';
    } catch (error) {
      toasts.show(error);
    }
  }
  onMount(() => {
    if (isTauri()) void loadBackups();
    if (isTauri()) void preferences.refreshCacheStatus().catch((error) => toasts.show(error));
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
  async function backup(action: 'export' | 'import' | 'preview') {
    if (catalogueBusy || restore) return;
    catalogueBusy = true;
    try {
      if (action === 'preview') {
        if (selectedBackup) await previewRestore(selectedBackup);
        return;
      }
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
    auditProgress = null;
    let unlisten: (() => void) | undefined;
    let repairStarted = false;
    try {
      unlisten = await listen<{ jobId: string; progress: NonNullable<typeof auditProgress> }>(
        'catalogue-audit-progress',
        ({ payload }) => {
          if (payload.jobId !== auditId) return;
          // The first event confirms the native cancellation token is registered.
          const pendingCancel = !auditProgress && cancellingAudit;
          auditProgress = payload.progress;
          if (pendingCancel) void sendAuditCancellation(jobId);
        },
      );
      if (cancellingAudit) return;
      audit = null;
      repairStarted = repair;
      audit = await invoke('catalogue_audit', { repair, jobId });
    } catch (error) {
      toasts.show(error);
    } finally {
      auditId = null;
      if (unlisten) {
        void releaseListener(unlisten, (error) => recordError('Storage', error, 'Stop audit progress'));
      }
      cancellingAudit = false;
      // Repair commits independently undoable batches, even if a later batch fails.
      if (repairStarted) {
        await Promise.all([undo.refresh(), refreshCatalogue()]).catch((error) =>
          toasts.show(`Could not refresh the catalogue after storage repair: ${String(error)}`),
        );
      }
      catalogueBusy = false;
    }
  }
  function cancelAudit() {
    if (!auditId || cancellingAudit) return;
    cancellingAudit = true;
    if (auditProgress) void sendAuditCancellation(auditId);
  }
  async function sendAuditCancellation(jobId: string) {
    try {
      await invoke('cancel_catalogue_audit', { jobId });
    } catch (error) {
      if (auditId !== jobId) return;
      cancellingAudit = false;
      toasts.show(error);
    }
  }
</script>

{#if isTauri()}<SyncSettings />{/if}
<SettingsSection target="location" title="Music storage" label="Managed music storage">
  {#if isTauri()}<DataLocation />{/if}
  <StorageUsage />
</SettingsSection>
<SettingsSection target="cache" summary={preferences.value.cacheEnabled ? "Enabled · " + (preferences.cacheStatus?.tracks ?? 0) + " tracks cached" : "Off"} title="Online audio cache">
  <SettingBoolean kind="switch" label="Enable online audio cache"
    description="Reuse streamed audio. At either limit, the least recently used tracks are removed first."
    checked={preferences.value.cacheEnabled}
    onchange={(e) => preferences.update({ cacheEnabled: e.currentTarget.checked })}
  />
  <div class="grid gap-4 sm:grid-cols-2">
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
  <SettingField label="Cache size limit in GB" description="Default 5 GB. Use 0 for unlimited space.">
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
  </div>
  {#if preferences.cacheStatus}<p class="text-xs text-zinc-400" role="status">
      {preferences.cacheStatus.tracks} tracks cached &middot; {(
        preferences.cacheStatus.bytes /
        1024 /
        1024
      ).toFixed(1)} MB
    </p>{/if}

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
<SettingsSection target="backup" summary="Export, import or restore a backup" title="Catalogue backup & recovery" label="Catalogue backup and recovery"
  description="Import a JSON backup to merge tracks by YouTube ID. Matching metadata and playlists use the backup values. Downloads stay on this device.">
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
          disabled={catalogueBusy}
          value={selectedBackup}
          onchange={(value) => (selectedBackup = value)}
          options={[
            { value: '', label: 'Choose a backup' },
            ...localBackups.map((b) => ({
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
      onclick={() => void backup('preview')}>Preview restore</button
    >
  {/if}
</SettingsSection>
<SettingsSection target="snapshots" summary="Export listening history or track characteristics" title="Data snapshots" label="Data snapshots"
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
<SettingsSection target="integrity" expanded={!!auditId} summary={auditId ? "Checking storage…" : "Check or repair local files"} title="Storage integrity" label="Storage consistency"
  description="Check files and audio hashes. Repair recovers valid assets and flags missing or corrupt downloads.">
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
        onclick={cancelAudit}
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
