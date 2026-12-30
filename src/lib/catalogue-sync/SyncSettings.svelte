<script module lang="ts">
  import { tasks } from '$lib/stores/tasks.svelte';
  import type { Conflict, MergePreview } from './sync.svelte';
  type ConnectionProgress =
    | { phase: 'authorizing' | 'checkingAccount' | 'applying' }
    | { phase: 'reading'; files: number };
  let preview = $state<MergePreview>();
  let conflicts = $state<Conflict[]>([]);
  let busy = $state(false);
  let connection = $state<ConnectionProgress>();
  let error = $state('');
  let disconnect = $state(false);
  let removing = $state<string>();
</script>

<script lang="ts">
  import { Channel, invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { LoaderCircle, RefreshCw } from 'lucide-svelte';
  import Modal from '$lib/components/Modal.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import { catalogueSync as sync } from './sync.svelte';

  const categories = [
    { key: 'tracks', label: 'Collections' },
    { key: 'favorites', label: 'Favorites' },
    { key: 'playlists', label: 'Playlists' },
    { key: 'edits', label: 'Manual metadata edits' },
  ] as const;

  const fields: Record<string, string> = {
    titles: 'Titles',
    artists: 'Artists',
    context: 'Context description',
    album: 'Album',
  };
  const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

  function display(value: unknown): string {
    if (value == null || value === '' || (Array.isArray(value) && value.length === 0)) return 'Empty';
    if (Array.isArray(value)) {
      return value.map((item: unknown) =>
        typeof item === 'object' && item && 'name' in item ? String(item.name) : String(item),
      ).join(' · ');
    }
    return String(value);
  }

  async function action(work: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      await work();
    } catch (failure) {
      error = String(failure);
    } finally {
      busy = false;
    }
  }

  function refreshStatus() {
    void action(() => sync.refresh());
  }

  onMount(refreshStatus);

  $effect(() => {
    const status = sync.status;
    if (!status?.connected) {
      conflicts = [];
      return;
    }
    let active = true;
    void invoke<Conflict[]>('catalogue_sync_conflicts')
      .then((items) => { if (active) conflicts = items; })
      .catch((failure) => { if (active) error = String(failure); });
    return () => { active = false; };
  });

  function connect() {
    void action(async () => {
      connection = { phase: 'authorizing' };
      const progress = new Channel<ConnectionProgress>((event) => {
        if (connection) connection = event;
      });
      try {
        preview = await invoke<MergePreview>('catalogue_sync_preview', { progress });
      } finally {
        connection = undefined;
      }
    });
  }

  function closePreview() {
    void action(async () => {
      preview = undefined;
      // Native cancellation clears the pending preview for the whole app.
      await invoke('catalogue_sync_cancel_preview');
    });
  }

  function confirm() {
    void action(async () => {
      await invoke('catalogue_sync_confirm');
      preview = undefined;
      await sync.refresh();
      await sync.run(true);
    });
  }

  function syncNow() {
    if (status?.consentRequired) {
      connect();
    } else if (status?.blocked) {
      send('catalogue_sync_recheck', undefined, true);
    } else {
      error = '';
      void sync.run(true).catch((failure) => { error = String(failure); });
    }
  }

  function send(command: string, args?: Record<string, unknown>, run = false) {
    void action(async () => {
      await invoke(command, args);
      disconnect = false;
      removing = undefined;
      await sync.refresh();
      if (run) await sync.run(true);
    });
  }

  let status = $derived(sync.status);
  let transferring = $derived(tasks.isRunning('sync.transfer'));
  let locked = $derived(busy || transferring || sync.running || !!sync.status?.busy);
  let message = $derived(error || status?.blocked || (!connection && status?.error));

  // A snapshot can observe the native lock during sign-in or another operation.
  // Only poll while this page is visible and the local operation has settled.
  $effect(() => {
    if (!status?.busy || busy || transferring || sync.running || error) return;
    const retry = setTimeout(refreshStatus, 1500);
    return () => clearTimeout(retry);
  });
</script>

<SettingsSection target="sync" title="Google Drive sync"
  description="Sync your catalogue and listening history every 24 hours. Audio stays on each device.">
  <details class="text-xs text-zinc-400">
    <summary class="cursor-pointer">What syncs?</summary>
    <p class="mt-2 leading-5">Collections, favorites, playlists, metadata, 90 days of events, 18 months of daily statistics and lifetime track totals.</p>
  </details>
  {#if !status && busy}
    <p class="text-sm text-zinc-400" role="status">Loading sync settings…</p>
  {:else if status && !status.available}
    <p class="text-sm text-zinc-400">Google Drive sync is unavailable on this platform.</p>
  {:else if !status?.enabled}
    <button class="button-primary" type="button" disabled={locked || !status?.available} onclick={connect}>
      {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {connection ? 'Connecting…' : 'Connect Google Drive'}
    </button>
  {:else}
    <dl class="grid grid-cols-2 gap-3 rounded-xl border border-zinc-800 p-4 text-sm sm:grid-cols-4">
      <div><dt class="text-zinc-400">Status</dt><dd>{status.consentRequired ? 'Google authorization required' : status.blocked ? 'Needs attention' : transferring ? 'Syncing' : 'Connected'}</dd></div>
      <div><dt class="text-zinc-400">Pending upload</dt><dd>{status.pending}</dd></div>
      <div><dt class="text-zinc-400">Waiting for batches</dt><dd>{status.waiting}</dd></div>
      <div><dt class="text-zinc-400">Last sync</dt><dd>{status.lastSync ? date.format(status.lastSync) : 'Not synced yet'}</dd></div>
    </dl>
    <div class="flex flex-wrap items-center gap-2">
      <button type="button" class="button-primary" disabled={locked} onclick={syncNow}>
        <RefreshCw class="size-4" aria-hidden="true" />Sync now
      </button>
      <button type="button" class="button-secondary" disabled={locked} onclick={() => disconnect = true}>Disconnect</button>
    </div>
  {/if}

  {#if connection}
    <p class="flex items-center gap-2 text-sm text-zinc-400" role="status">
      {#if status?.connected}
        <LoaderCircle class="size-4 shrink-0 animate-spin" aria-hidden="true" />
      {/if}
      {#if connection.phase === 'authorizing'}
        Waiting for Google sign-in…
      {:else if connection.phase === 'checkingAccount'}
        Checking your Google Drive account…
      {:else if connection.phase === 'reading'}
        Reading the Drive catalogue…
        {#if connection.files === 1}1 file checked.
        {:else if connection.files > 1}{connection.files} files checked.{/if}
      {:else}
        Preparing the catalogue merge preview…
      {/if}
    </p>
  {/if}

  {#if message}
    <p role="alert" class="rounded-lg border border-amber-700/50 bg-amber-950/40 p-3 text-sm text-amber-100">{message}</p>
    {#if error && (!status || status.busy)}
      <button type="button" class="button-secondary" disabled={busy || sync.running} onclick={refreshStatus}>
        Refresh sync status
      </button>
    {/if}
  {/if}
</SettingsSection>

{#if status?.enabled}
  <SettingsSection target="devices" summary={status.peers.length ? status.peers.length + " connected · " + (status.peers.every(peer => peer.matches) ? "Catalogues match" : "Check revisions") : "No other devices"} title="Devices"
    description="Compare the latest revision confirmed by each device. A device must sync again to confirm newer changes.">
    <p class="text-sm text-zinc-400">This device <span class="font-mono text-zinc-200">{status.device.slice(0, 8)}</span>
      · revision {status.progress[status.device] ?? 0}</p>
    {#each status.peers as peer (peer.device)}
      <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 border-t border-zinc-800 py-2 text-sm">
        <span class="font-mono">{peer.device.slice(0, 8)}</span>
        <span class="text-zinc-400">Updated {date.format(peer.at)}</span>
        <span>{peer.matches === false ? 'Checksum mismatch' : peer.matches === true ? 'Same catalogue' :
          (peer.progress[status.device] ?? 0) >= (status.progress[status.device] ?? 0)
            ? 'Different revision' : 'Waiting for this device’s edits'}</span>
        <button type="button" class="button-secondary" disabled={locked}
          aria-label={`Remove device ${peer.device.slice(0, 8)}`} onclick={() => removing = peer.device}>Remove</button>
      </div>
    {:else}
      <p class="text-sm text-zinc-400">No other devices have confirmed a sync.</p>
    {/each}
  </SettingsSection>

  <SettingsSection target="conflicts" summary={conflicts.length ? conflicts.length + " unresolved" : "All resolved"} expanded={conflicts.length > 0} title="Metadata conflicts"
    description="Choose which value to keep when two devices edited the same field while offline. Your choice is shared on the next sync.">
    {#each conflicts as conflict (conflict.key.entity + conflict.field)}
      <div class="space-y-2 border-t border-zinc-800 pt-3">
        <h3 class="font-medium">{conflict.title || conflict.key.entity}</h3>
        <p class="text-sm text-zinc-400">{fields[conflict.field] ?? conflict.field}</p>
        <div class="flex flex-wrap gap-2">
          {#each conflict.choices as choice}
            <button type="button" class="button-secondary max-w-full text-left wrap-anywhere" disabled={locked}
              onclick={() => send('catalogue_sync_resolve', { key: conflict.key, field: conflict.field, value: choice }, status?.enabled)}>
              Keep {display(choice)}
            </button>
          {/each}
        </div>
      </div>
    {:else}
      <p class="text-sm text-zinc-400">No unresolved metadata conflicts.</p>
    {/each}
  </SettingsSection>
{:else if status}
  <p id="devices" class="text-sm text-zinc-400">Connect Google Drive to see synced devices.</p>
  <p id="conflicts" class="text-sm text-zinc-400">Connect Google Drive to review metadata conflicts.</p>
{/if}

{#if preview}
  {@const data = preview}
  <Modal title={data.reconnect ? 'Reconnect Google Drive' : 'Review catalogue merge'} onclose={closePreview} {busy}>
    {#if data.rebuild}
      <p class="text-sm text-amber-200">Drive has no catalogue history for this app. Resonance will back up this device, start a new sync history and upload its current catalogue. Reconnect other devices after the upload finishes.</p>
    {:else}
      <p class="text-sm text-zinc-400">Matching tracks and playlists are merged by ID. Resonance backs up your catalogue before the initial merge.</p>
    {/if}
    <table class="my-4 w-full text-left text-sm">
      <thead class="text-zinc-400"><tr><th scope="col" class="pb-2">Items</th><th scope="col" class="pb-2">This device</th><th scope="col" class="pb-2">Drive</th></tr></thead>
      <tbody>
        {#each categories as category (category.key)}
          <tr class="border-t border-zinc-800">
            <th scope="row" class="py-2 pr-2 font-normal">{category.label}</th>
            <td>{data.local[category.key]}</td>
            <td>{data.remote[category.key]}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if error}<p class="mb-3 text-sm text-amber-200" role="alert">{error}</p>{/if}
    <div class="flex flex-wrap justify-end gap-2">
      <button type="button" class="button-secondary" disabled={busy} data-initial-focus onclick={closePreview}>Cancel</button>
      <button type="button" class="button-primary" disabled={busy} onclick={confirm}>{data.rebuild ? 'Upload this catalogue' : data.reconnect ? 'Authorize and sync' : 'Merge and enable sync'}</button>
    </div>
  </Modal>
{/if}

{#if removing}
  <Modal title="Remove device?" onclose={() => removing = undefined} {busy}>
    <p class="text-sm text-zinc-300">Device {removing.slice(0, 8)} will disconnect from this Google account
      on its next sync. It keeps its local catalogue and can reconnect to the same account. Update both devices first.</p>
    <div class="mt-4 flex justify-end gap-2">
      <button type="button" class="button-secondary" disabled={busy} data-initial-focus onclick={() => removing = undefined}>Cancel</button>
      <button type="button" class="button-secondary text-red-300" disabled={busy}
        onclick={() => send('catalogue_sync_remove_device', { device: removing })}>Remove device</button>
    </div>
  </Modal>
{/if}

{#if disconnect}
  <Modal title="Disconnect Google Drive?" onclose={() => disconnect = false} {busy}>
    <p class="text-sm text-zinc-400">Sync stops on this device. Pending edits are kept for the same Google account when you reconnect.</p>
    <div class="mt-4 flex flex-wrap justify-end gap-2">
      <button type="button" class="button-secondary" disabled={busy} data-initial-focus onclick={() => disconnect = false}>Cancel</button>
      <button type="button" class="button-primary" disabled={busy}
        onclick={() => send('catalogue_sync_disconnect')}>Disconnect</button>
    </div>
  </Modal>
{/if}
