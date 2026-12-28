<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { tasks } from '$lib/stores/tasks.svelte';
  import { downloads } from './downloads.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { removeTrack } from '$lib/services/track-batch';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import CollectionPage from '$lib/components/CollectionPage.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import { X, RotateCcw, Trash2, ChevronDown } from 'lucide-svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import { jobErrorMessage } from '$lib/services/job-error';

  const tabs = [
    { id: 'downloaded', label: 'Downloaded' },
    { id: 'history', label: 'Download History' },
  ] as const;
  let tab = $derived(page.url.searchParams.get('tab') === 'history' ? 'history' : 'downloaded');
  let filter = $state('all');
  const visible = $derived.by(() => {
    if (filter === 'all') return downloads.jobIds;
    return downloads.jobIds.filter((id) => {
      const job = downloads.getJob(id);
      if (job.stage === 'cancelled') return false;
      if (job.stage === 'completed') return filter === 'completed';
      if (job.stage === 'failed' || (job.stage === 'interrupted' && !job.storageBlocked)) {
        return filter === 'error';
      }
      return filter === 'queue';
    });
  });
  function selectTab(id: string) {
    const url = new URL(page.url);
    if (id === 'history') url.searchParams.set('tab', 'history');
    else url.searchParams.delete('tab');
    void goto(url, { keepFocus: true, noScroll: true, replaceState: true });
  }
  function tabKey(event: KeyboardEvent) {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const next =
      event.key === 'Home'
        ? 'downloaded'
        : event.key === 'End'
          ? 'history'
          : tab === 'history'
            ? 'downloaded'
            : 'history';
    selectTab(next);
    document.getElementById(`downloads-tab-${next}`)?.focus();
  }
</script>

<div class="page-content">
  <PageHeader back="Library" title="Downloads">
    <div role="tablist" aria-label="Downloads views" class="flex flex-wrap gap-2">
      {#each tabs as item}
        <button
          role="tab"
          id={`downloads-tab-${item.id}`}
          aria-controls="downloads-panel"
          aria-selected={tab === item.id}
          tabindex={tab === item.id ? 0 : -1}
          onkeydown={tabKey}
          onclick={() => selectTab(item.id)}
          class="flex min-h-11 items-center gap-2 rounded-full border px-4 text-sm font-medium transition-colors {tab ===
          item.id
            ? 'border-emerald-400/30 bg-emerald-400/10 text-emerald-300'
            : 'border-zinc-800 bg-zinc-900/50 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
          >{item.label}{#if item.id === 'history' && downloads.activeCount}<span
              aria-hidden="true"
              class="rounded-full bg-emerald-400/10 px-2 text-xs text-emerald-300"
              >{downloads.activeCount}</span
            >{/if}</button
        >
      {/each}
    </div>
  </PageHeader>
  <div
    id="downloads-panel"
    role="tabpanel"
    aria-labelledby={`downloads-tab-${tab}`}
    tabindex="0"
    class="min-w-0 space-y-6"
  >
    {#if tab === 'downloaded'}
      <CollectionPage scope="downloaded" embedded />
    {:else}
      {#if !connectivity.online}<p role="status" class="text-sm text-zinc-400">
          Your device is offline. Downloads will resume when you reconnect.
        </p>
      {:else if connectivity.source === 'unreachable'}<p
          role="status"
          class="text-sm text-zinc-400"
        >
          YouTube is unreachable. Downloads will retry up to three times with increasing delays.
        </p>{/if}
      {#if tasks.active.some(task => task.kind === 'youtube.download' && task.reason === 'higher_priority')}
        <p role="status" class="text-sm text-zinc-400">
          Download paused for a higher-priority YouTube request. It will resume automatically.
        </p>
      {/if}
      {#if downloads.storagePaused}
        <p role="status" class="text-sm text-amber-300">
          Downloads are waiting for disk space. They will resume automatically when space is
          available.
        </p>
      {/if}
      <div class="flex flex-wrap items-center gap-2">
        <div class="relative">
          <select aria-label="Filter download history" bind:value={filter}
            class="min-h-11 rounded-lg border border-zinc-700 bg-zinc-900 appearance-none pl-3 pr-10 text-sm">
            <option value="all">All downloads</option>
            <option value="queue">Queue</option>
            <option value="completed">Completed</option>
            <option value="error">Error</option>
          </select>
          <ChevronDown class="pointer-events-none absolute right-3 top-1/2 size-4 -translate-y-1/2 text-zinc-400" aria-hidden="true" />
        </div>
        <div class="ml-auto flex flex-wrap justify-end gap-2">
        {#if downloads.hasInterrupted || downloads.storagePaused}<button
            class="button-secondary"
            onclick={() => void downloads.resumeInterrupted().catch((error) => toasts.show(error))}
            >Resume interrupted downloads</button
          >{/if}
        <button
          class="button-secondary"
          disabled={!downloads.canCancel}
          onclick={() => void downloads.cancelAll()}>Cancel all downloads</button
        >
        <button
          class="button-secondary"
          disabled={!downloads.jobIds.length}
          onclick={() => downloads.clearHistory()}>Clear download history</button
        >
        </div>
      </div>
      {#if visible.length}
        <VirtualList
          items={visible}
          rowHeight={120}
          getKey={(id) => id}
          label="Download jobs"
          pageScroll
        >
          {#snippet children(id)}
            {@const job = downloads.getJob(id)}
            {@const error = job.error && jobErrorMessage(job.error)}
            <article
              class="flex h-28 min-w-0 items-center gap-3 border border-zinc-800 bg-zinc-900/50 px-3"
            >
              <TrackCover track={job.track} size="md" />
              <div class="min-w-0 flex-1 space-y-2">
                <p class="truncate text-sm font-medium">{job.title}</p>
                <p class="truncate text-xs text-zinc-400" title={error}>
                  {job.storageBlocked && job.stage === 'interrupted'
                    ? 'Waiting for disk space'
                    : job.stage === 'waiting'
                      ? 'Waiting for connection'
                      : job.stage === 'cooldown'
                        ? 'HTTP 403 · Retrying after cooldown'
                        : job.stage}{job.percent === null
                    ? ''
                    : ` · ${job.percent.toFixed(0)}%`}{job.stage === 'failed' && error
                    ? ` · ${error}`
                    : ''}
                </p>
                {#if job.percent !== null}<progress
                    aria-label={`Download progress for ${job.title}`}
                    max="100"
                    value={job.percent}
                    class="h-1.5 w-full accent-emerald-400"
                  ></progress>{/if}
              </div>
              {#if ['failed', 'cancelled', 'interrupted'].includes(job.stage) && !job.storageBlocked}
                <button
                  class="icon-button"
                  aria-label={`Retry download ${job.title}`}
                  onclick={() => downloads.retry(job.jobId)}><RotateCcw class="h-5 w-5" /></button
                >
              {:else if job.stage === 'completed'}
                <button
                  class="icon-button text-rose-400"
                  aria-label={`Delete download ${job.title}`}
                  disabled={!library.snapshot(job.track).downloaded}
                  onclick={() => void removeTrack(job.track, 'delete-download')}
                  ><Trash2 class="h-5 w-5" /></button
                >
              {:else}
                <button
                  class="icon-button"
                  aria-label={`Cancel download ${job.title}`}
                  disabled={job.stage === 'cancelling'}
                  onclick={() => void downloads.cancel(job.jobId)}><X class="h-5 w-5" /></button
                >
              {/if}
            </article>
          {/snippet}
        </VirtualList>
      {:else if downloads.jobIds.length}
        <p class="text-sm text-zinc-400">No downloads match this filter.</p>
      {:else}
        <div class="panel space-y-3 text-sm text-zinc-400">
          <p>
            No downloads yet. Download a track from its ⋯ menu, or download an entire playlist from
            its playlist page.
          </p>
          <a class="button-secondary inline-flex" href="/collections">Open Collections</a>
        </div>
      {/if}
    {/if}
  </div>
</div>
