<script lang="ts">
  import { onMount } from 'svelte';
  import { RefreshCw } from 'lucide-svelte';
  import SettingsSection from './SettingsSection.svelte';
  import {
    ERROR_LOG_PAGE_SIZE,
    pruneErrorLog,
    readErrorLog,
    type ErrorLogEntry,
  } from '$lib/services/error-log';

  let entries = $state.raw<ErrorLogEntry[]>([]);
  let query = $state('');
  const filtered = $derived(entries.filter(entry =>
    [entry.area, entry.message, entry.context].join(' ').toLowerCase().includes(query.trim().toLowerCase())
  ));
  let isLoading = $state(false);
  let hasOlder = $state(false);
  let error = $state('');
  const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'medium' });

  async function load(older = false) {
    isLoading = true;
    error = '';
    try {
      if (!older) await pruneErrorLog();
      const next = await readErrorLog(older ? entries.at(-1) : undefined);
      entries = older ? [...entries, ...next] : next;
      hasOlder = next.length === ERROR_LOG_PAGE_SIZE;
    } catch {
      error = 'Could not read the error log. Try refreshing.';
    } finally {
      isLoading = false;
    }
  }

  onMount(() => {
    void load();
  });
</script>

<SettingsSection
  target="errors" title="Error Log"
  description="Errors stay on this device for 30 days."
>
  <div class="flex items-center gap-2">
    <input type="search" class="field min-w-0 grow text-sm" aria-label="Filter loaded errors"
      placeholder="Filter loaded errors" bind:value={query} />
    <button
      type="button"
      class="button-secondary shrink-0"
      disabled={isLoading}
      onclick={() => void load()}
    >
      <RefreshCw class="size-4" aria-hidden="true" />
      Refresh
    </button>
  </div>
  {#if entries.length && !filtered.length}
    <p role="status" class="text-sm text-zinc-400">No matching errors in the loaded history.</p>
  {/if}
  {#if error}
    <p class="text-sm text-rose-300" role="alert">{error}</p>
  {:else if entries.length === 0}
    <p class="text-sm text-zinc-400">{isLoading ? 'Loading errors…' : 'No errors recorded.'}</p>
  {/if}
  {#if entries.length}
    <ul class="divide-y divide-zinc-800" aria-label="Recorded errors">
      {#each filtered as entry (entry.id)}
        <li class="py-3">
          <div class="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-sm">
            <span class="font-medium text-zinc-100">{entry.area}</span>
            <time class="text-xs text-zinc-400" datetime={new Date(entry.at).toISOString()}
              >{date.format(entry.at)}</time
            >
          </div>
          <p class="mt-1 text-sm wrap-anywhere whitespace-pre-wrap text-zinc-200">
            {entry.message}
          </p>
          {#if entry.context}<p class="mt-1 text-xs wrap-anywhere text-zinc-400">
              {entry.context}
            </p>{/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if hasOlder}
    <button
      type="button"
      class="button-secondary self-start"
      disabled={isLoading}
      onclick={() => void load(true)}>Load older errors</button
    >
  {/if}
</SettingsSection>
