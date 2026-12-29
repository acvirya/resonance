<script module lang="ts">
  interface Filters { minDuration: number; maxDuration: number }
  interface Channel { channelId: string; name: string; subscribedAt: number | null }
  let minimum = $state<number>();
  let maximum = $state<number>();
  let saved = $state<Filters>();
  let saving = $state(false);
  let channels = $state.raw<Channel[]>();
  let removing = $state<string>();
</script>

<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { Trash2 } from 'lucide-svelte';
  import { onMount } from 'svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';

  let error = $state('');
  let channelError = $state('');
  let sort = $state('newest');
  const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true });
  const orderedChannels = $derived(sort === 'name'
    ? [...(channels ?? [])].sort((a, b) => collator.compare(a.name, b.name))
    : channels ?? []);
  const changed = $derived(saved && (minimum !== saved.minDuration || maximum !== saved.maxDuration));
  const invalidRange = $derived(maximum !== undefined && minimum !== undefined && maximum !== 0 && maximum < minimum);

  async function load() {
    error = '';
    try {
      saved = await invoke<Filters>('subscription_filters');
      minimum = saved.minDuration;
      maximum = saved.maxDuration;
    } catch (cause) {
      error = String(cause);
    }
  }

  async function save() {
    if (saving || !changed || invalidRange || minimum === undefined || maximum === undefined) return;
    const settings = { minDuration: minimum, maxDuration: maximum };
    saving = true;
    try {
      await invoke('subscription_configure', { settings });
      saved = settings;
      toasts.show('Subscription filters saved.', 'info');
    } catch (cause) {
      toasts.show(cause);
    } finally {
      saving = false;
    }
  }

  async function loadChannels() {
    channelError = '';
    try {
      channels = await invoke<Channel[]>('subscription_channels');
    } catch (cause) {
      channelError = String(cause);
    }
  }

  async function unsubscribe(channel: Channel) {
    if (removing) return;
    removing = channel.channelId;
    try {
      await invoke('subscription_set', { channelId: channel.channelId, name: channel.name, enabled: false });
      channels = channels?.filter((item) => item.channelId !== channel.channelId);
      toasts.show(`Unsubscribed from ${channel.name}.`, 'info');
    } catch (cause) {
      toasts.show(cause);
    } finally {
      removing = undefined;
    }
  }

  onMount(() => { if (!saving) void load(); if (!removing) void loadChannels(); });
</script>

<SettingsSection target="filters" summary={saved ? (saved.minDuration || 0) + "s minimum · " + (saved.maxDuration ? saved.maxDuration + "s maximum" : "No maximum") : "Duration and video type"} title="Subscription News filters"
  description="Resonance checks subscribed channels daily while the app is running. Home shows uploads from the last 30 days. Video entries identified as Shorts or live streams are excluded.">
  {#if saved}
    <form class="grid gap-4 sm:grid-cols-2" onsubmit={(event) => { event.preventDefault(); void save(); }}>
      <SettingField label="Minimum duration (seconds)" description="Only show videos at least this long. Enter 0 to remove the minimum.">
        {#snippet children(id, descriptionId)}
          <input {id} aria-describedby={descriptionId} class="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2.5 text-sm text-zinc-100"
            type="number" min="0" max="4294967295" step="1" required bind:value={minimum} />
        {/snippet}
      </SettingField>
      <SettingField label="Maximum duration (seconds)" description="Enter 0 for no maximum.">
        {#snippet children(id, descriptionId)}
          <input {id} aria-describedby={descriptionId} class="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2.5 text-sm text-zinc-100"
            type="number" min="0" max="4294967295" step="1" required bind:value={maximum} />
        {/snippet}
      </SettingField>
      {#if invalidRange}
        <p role="status" class="text-sm text-amber-300">Maximum duration must be zero or at least the minimum duration.</p>
      {/if}
      <button type="submit" class="button-primary sm:col-span-2" disabled={!changed || invalidRange || saving}>Save filters</button>
    </form>
  {:else if error}
    <p role="status" class="text-sm text-amber-300">{error}</p>
    <button type="button" class="button-secondary" onclick={() => void load()}>Retry</button>
  {:else}
    <p role="status" class="text-sm text-zinc-400">Loading filters&hellip;</p>
  {/if}
</SettingsSection>

<SettingsSection target="channels" title="Subscribed channels" >
  {#if channels?.length}
    <SettingField label="Sort subscribed channels" description="Order channels by name or most recent subscription.">
      {#snippet children(id, descriptionId)}
        <SelectField {id} {descriptionId} label="Sort subscribed channels" value={sort}
          onchange={(value) => { sort = value; }}
          options={[{ value: 'newest', label: 'Newest first' }, { value: 'name', label: 'Name (A–Z)' }]} />
      {/snippet}
    </SettingField>
    <ul aria-label="Subscribed channels" class="divide-y divide-zinc-800">
      {#each orderedChannels as channel (channel.channelId)}
        <li class="flex min-w-0 items-center justify-between gap-3 py-2">
          <div class="min-w-0">
            <div class="truncate text-sm font-medium" title={channel.name}>{channel.name}</div>
            {#if channel.subscribedAt !== null}
              <p class="text-xs text-zinc-400">Subscribed {new Date(channel.subscribedAt).toLocaleDateString()}</p>
            {/if}
          </div>
          <button type="button" class="icon-button shrink-0" aria-label={`Unsubscribe from ${channel.name}`}
            title={`Unsubscribe from ${channel.name}`} disabled={!!removing} onclick={() => void unsubscribe(channel)}>
            <Trash2 class="size-4" />
          </button>
        </li>
      {/each}
    </ul>
  {:else if channelError}
    <p role="status" class="text-sm text-amber-300">{channelError}</p>
    <button type="button" class="button-secondary" onclick={() => void loadChannels()}>Retry loading channels</button>
  {:else if channels}
    <p class="text-sm text-zinc-400">You haven’t subscribed to any channels yet.</p>
  {:else}
    <p role="status" class="text-sm text-zinc-400">Loading channels&hellip;</p>
  {/if}
</SettingsSection>
