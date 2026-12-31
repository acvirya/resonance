<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { ChevronDown, RefreshCw } from 'lucide-svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import ListeningStats from './ListeningStats.svelte';
  import { eventHistory, type EventAction, type HistoryEvent } from './history';

  const actionLimit = 30;
  const detailLimit = 100;
  let actions = $state.raw<EventAction[]>([]);
  let query = $state('');
  const filtered = $derived(actions.filter(action =>
    [action.label, action.origin, action.actionId].join(' ').toLowerCase().includes(query.trim().toLowerCase())
  ));
  let openId = $state<string | null>(null);
  let events = $state.raw<HistoryEvent[]>([]);
  let loading = $state(false);
  let loadingEvents = $state(false);
  let hasOlder = $state(false);
  let error = $state('');
  let detailError = $state('');
  let actionRevision = 0;
  let detailRevision = 0;

  const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'medium' });

  onMount(() => {
    void loadActions();
  });

  async function loadActions(older = false) {
    const revision = ++actionRevision;
    loading = true;
    error = '';
    try {
      await eventHistory.flush();
      const page = await invoke<EventAction[]>('events_actions', {
        before: older ? (actions.at(-1)?.lastSequence ?? null) : null,
      });
      if (revision !== actionRevision) return;
      const known = new Set(actions.map((item) => item.actionId));
      actions = older ? [...actions, ...page.filter((item) => !known.has(item.actionId))] : page;
      hasOlder = page.length === actionLimit;
      if (!older && openId) {
        // Retention may have removed early events, or the action itself.
        await selectAction(page.some((action) => action.actionId === openId) ? openId : null);
      }
    } catch (cause) {
      if (revision === actionRevision) error = String(cause);
    } finally {
      if (revision === actionRevision) loading = false;
    }
  }

  async function loadEvents(actionId: string, more = false) {
    const revision = ++detailRevision;
    loadingEvents = true;
    detailError = '';
    try {
      const page = await invoke<HistoryEvent[]>('events_detail', {
        actionId,
        after: more ? (events.at(-1)?.sequence ?? null) : null,
      });
      if (openId === actionId && revision === detailRevision) {
        events = more ? [...events, ...page] : page;
        const index = actions.findIndex((item) => item.actionId === actionId);
        const current = actions[index];
        if (current) {
          const eventCount = page.length < detailLimit
            ? events.length
            : Math.max(current.eventCount, events.length);
          if (eventCount !== current.eventCount) actions = actions.with(index, { ...current, eventCount });
        }
      }
    } catch (cause) {
      if (openId === actionId && revision === detailRevision) detailError = String(cause);
    } finally {
      if (revision === detailRevision) loadingEvents = false;
    }
  }

  async function selectAction(actionId: string | null) {
    openId = actionId;
    detailRevision += 1;
    events = [];
    loadingEvents = false;
    detailError = '';
    if (actionId) await loadEvents(actionId);
  }
</script>

{#snippet timestamp(at: number)}
  {@const value = new Date(at)}
  {#if Number.isFinite(value.getTime())}
    <time datetime={value.toISOString()}>{date.format(value)}</time>
  {:else}
    <span>Unknown date</span>
  {/if}
{/snippet}

<SettingsSection target="statistics" title="Listening statistics" description="Listening totals across all tracks.">
  <ListeningStats />
</SettingsSection>

<SettingsSection
  target="events" title="Events Log"
  description="Expand an action to see its events in order."
>
  <div class="flex items-center gap-2">
    <input type="search" class="field min-w-0 grow text-sm" aria-label="Filter loaded actions"
      placeholder="Filter loaded actions" bind:value={query} />
    <button
      type="button"
      class="button-secondary shrink-0"
      disabled={loading}
      onclick={() => void loadActions()}
    >
      <RefreshCw class="size-4" aria-hidden="true" /> Refresh
    </button>
  </div>
  {#if actions.length && !filtered.length}
    <p role="status" class="text-sm text-zinc-400">No matching actions in the loaded history.</p>
  {/if}

  {#if error}<p role="alert" class="text-sm text-rose-400">{error}</p>{/if}
  {#if actions.length === 0 && !error}
    <p class="text-sm text-zinc-400" role="status">
      {loading ? 'Loading events…' : 'No events recorded yet.'}
    </p>
  {/if}

  <div class="divide-y divide-zinc-800">
    {#each filtered as action (action.actionId)}
      <section>
        <button
          type="button"
          class="flex w-full min-w-0 items-center gap-3 py-3 text-left"
          aria-expanded={openId === action.actionId}
          aria-controls={`action-${action.actionId}`}
          onclick={() => void selectAction(openId === action.actionId ? null : action.actionId)}
        >
          <ChevronDown
            class={`size-4 shrink-0 text-zinc-400 ${openId === action.actionId ? '' : '-rotate-90'}`}
            aria-hidden="true"
          />
          <span class="min-w-0 grow">
            <span class="block font-medium wrap-anywhere">{action.label}</span>
            <span class="block text-xs text-zinc-400">
              {@render timestamp(action.occurredAt)}
              <span class="capitalize"> · {action.origin}</span>
            </span>
          </span>
          <span class="shrink-0 text-xs text-zinc-400"
            >{action.eventCount} {action.eventCount === 1 ? 'event' : 'events'}</span
          >
        </button>

        <div id={`action-${action.actionId}`} hidden={openId !== action.actionId}>
          {#if openId === action.actionId}
            <p class="mb-2 text-xs wrap-anywhere text-zinc-400">
              Action ID <code>{action.actionId}</code>
            </p>
            {#if detailError}<p role="alert" class="text-sm text-rose-400">{detailError}</p>{/if}
            <ol class="grid gap-2 pb-3" aria-label="Recorded events">
              {#each events as event (event.eventId)}
                <li class="min-w-0 rounded-lg bg-zinc-900 p-3">
                  <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-sm">
                    <span class="text-xs text-zinc-400">{event.sourceDevice ? `Device ${event.sourceDevice.slice(0, 8)} · #${event.sourceSequence}` : `This device · #${event.sequence}`}</span>
                    <span class="font-medium wrap-anywhere">{event.eventType}</span>
                    <span class="text-xs text-zinc-400">{@render timestamp(event.occurredAt)}</span>
                    <span class="text-xs text-zinc-400 capitalize">{event.origin}</span>
                  </div>
                  <p class="mt-1 text-xs wrap-anywhere text-zinc-400">
                    Event ID <code>{event.eventId}</code> · Schema v{event.schemaVersion}
                  </p>
                  <dl
                    class="mt-2 grid gap-x-4 gap-y-1 text-xs sm:grid-cols-[minmax(0,10rem)_minmax(0,1fr)]"
                  >
                    {#each Object.entries(event.payload) as [field, value] (field)}
                      <dt class="wrap-anywhere text-zinc-400">{field}</dt>
                      <dd class="font-mono wrap-anywhere">
                        {value === null ? 'null' : String(value)}
                      </dd>
                    {/each}
                  </dl>
                </li>
              {/each}
            </ol>
            {#if loadingEvents}<p role="status" class="pb-3 text-sm text-zinc-400">
                Loading action events…
              </p>{/if}
            {#if !loadingEvents && (detailError || events.length < action.eventCount)}
              <button
                type="button"
                class="button-secondary mb-3"
                onclick={() => void loadEvents(action.actionId, events.length > 0)}
              >
                {detailError ? 'Retry' : 'Load more events'}
              </button>
            {/if}
          {/if}
        </div>
      </section>
    {/each}
  </div>

  {#if hasOlder}
    <button
      type="button"
      class="button-secondary self-start"
      disabled={loading}
      onclick={() => void loadActions(true)}>Load older actions</button
    >
  {/if}
</SettingsSection>
