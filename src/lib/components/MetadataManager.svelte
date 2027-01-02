<script module lang="ts">
  import type { MetadataJob, MetadataJobPage } from '$lib/types/metadata-ai';
  let mutation = $state('');
  let revision = $state(0);
  let bulkAction = $state<'clear' | 'confirm' | null>(null);
  let reviewJob = $state.raw<MetadataJob>();
</script>

<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    metadataAi,
    metadataChanged,
    metadataConnectionMessage,
    metadataPageSize,
  } from '$lib/services/metadata-ai';
  import { RangeLoader } from '$lib/services/range-loader.svelte';
  import Drawer from './Drawer.svelte';
  import VirtualList from './VirtualList.svelte';
  import { jobErrorMessage } from '$lib/services/job-error';
  import { refreshCatalogue, replaceCatalogueTrack } from '$lib/services/catalogue';
  import { library } from '$lib/stores/library.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import { pageMemory } from '$lib/stores/page-memory.svelte';
  import { resetPageScroll } from '$lib/services/page-scroll';
  import type {
    MetadataCategory,
    MetadataEdits,
    MetadataSettings,
  } from '$lib/types/metadata-ai';
  import MetadataModelSettings from './MetadataModelSettings.svelte';
  import MetadataProposal from './MetadataProposal.svelte';
  import MetadataReview from './MetadataReview.svelte';
  import MetadataUsageHistory from './MetadataUsageHistory.svelte';
  import Modal from './Modal.svelte';
  import SearchField from './SearchField.svelte';
  import TrackCover from './TrackCover.svelte';

  const categories = [
    { id: 'queue', name: 'Queue', empty: 'There are no jobs in the queue.' },
    { id: 'confirmation', name: 'Need Confirmation', empty: 'There are no suggestions to review.' },
    { id: 'extracted', name: 'Extracted', empty: 'No extracted metadata has been applied.' },
  ] as const;
  const labels = {
    queued: 'Queued',
    running: 'Extracting',
    submitted: 'Waiting for OpenRouter Batch',
    failed: 'Failed',
    ready: 'Ready for review',
    extracted: 'Applied',
  };
  const native = isTauri();
  const bulkDescriptionId = $props.id();
  let category = $derived(
    categories.find((item) => item.id === page.url.searchParams.get('filter')) ?? categories[0],
  );
  let usageTrack = $state.raw<MetadataJob['track']>();
  let extractedJob = $state.raw<MetadataJob>();
  let deletingHistory = $state(false);
  let view = $derived(pageMemory.get(`metadata:${category.id}`));
  let settings = $state<MetadataSettings>();
  const rowHeight = 112;
  const jobs = new RangeLoader<MetadataJob, Pick<MetadataJobPage, 'actionable' | 'failed'>>(metadataPageSize);
  let query = $state.raw<{ group: MetadataCategory; search: string }>();
  let clock = $state(Date.now());
  let retryAt = $derived(settings?.retryAt && settings.retryAt > clock ? settings.retryAt : null);
  let settingsRequest = 0;
  let connectionMessage = $derived(settings ? metadataConnectionMessage(settings) : null);

  function navigate(filter: MetadataCategory) {
    const url = new URL(page.url);
    url.searchParams.set('filter', filter);
    url.searchParams.delete('view');
    url.searchParams.delete('track');
    if (filter !== category.id) {
      const main = document.querySelector('main');
      const destination = pageMemory.get(url.pathname + url.search);
      destination.scroll = main?.scrollTop ?? 0;
      pageMemory.save(destination);
    }
    void goto(url, { keepFocus: true, noScroll: true });
  }

  async function loadSettings() {
    const request = ++settingsRequest;
    try {
      const result = await metadataAi.settings();
      if (request === settingsRequest) {
        settings = result;
        clock = Date.now();
      }
    } catch (failure) {
      if (request === settingsRequest) toasts.show(failure);
    }
  }

  onMount(() => {
    if (!native) return;
    let disposed = false;
    const refresh = () => {
      if (disposed) return;
      revision++;
      void loadSettings();
    };
    const stop = subscribeWithRetry(() => listen(metadataChanged, refresh), {
      onReady: refresh,
      onError: (failure) => {
        if (!disposed) toasts.show(failure);
        refresh();
      },
    });
    return () => {
      disposed = true;
      settingsRequest++;
      stop();
    };
  });

  $effect(() => pageMemory.save(view));
  $effect(() => {
    if (!retryAt) return;
    const timer = setTimeout(() => (clock = Date.now()), Math.min(retryAt - clock, 2_147_483_647));
    return () => clearTimeout(timer);
  });
  $effect(() => {
    if (!native) return;
    const search = view.search;
    const group = category.id;
    const route = page.url.pathname + page.url.search;
    revision;
    library.revision;
    const timer = setTimeout(() => {
      const changed = group !== query?.group || search !== query.search;
      if (changed) {
        query = { group, search };
        reviewJob = undefined;
      }
      jobs.reset(
        async (offset) => {
          const result = await metadataAi.jobs(group, search, offset);
          return { items: result.items, total: result.total, metadata: { actionable: result.actionable, failed: result.failed } };
        },
        changed ? Math.floor(pageMemory.get(route).scroll / rowHeight) : undefined,
      );
    }, 125);
    return () => clearTimeout(timer);
  });
  onDestroy(() => jobs.stop());

  async function deleteHistory() {
    await act('history', async () => {
      const count = await metadataAi.clearExtractedHistory();
      deletingHistory = false;
      toasts.show(`Removed ${count} entries from extracted metadata history.`, 'info');
    });
  }

  async function act(key: string, action: () => Promise<void>) {
    if (mutation) return;
    mutation = key;
    try {
      await action();
      if (reviewJob?.track.youtubeId === key) reviewJob = undefined;
      revision++;
      void loadSettings();
    } catch (failure) {
      toasts.show(failure);
    } finally {
      mutation = '';
    }
  }

  async function approve(id: string, token: string, replace: boolean, edits: MetadataEdits) {
    const updated = await metadataAi.approve(id, token, replace, edits);
    replaceCatalogueTrack(updated);
    void undo.refresh();
    toasts.show('AI metadata applied. You can undo this change in Settings.', 'info');
  }

  async function retryFailed() {
    await act('retry', async () => {
      const count = await metadataAi.retryFailed();
      toasts.show(`Queued ${count} failed ${count === 1 ? 'track' : 'tracks'} for retry.`, 'info');
    });
  }

  async function applyBulkAction() {
    if (!bulkAction) return;
    const clear = bulkAction === 'clear';
    await act(bulkAction, async () => {
      const count = await (clear ? metadataAi.clearQueue() : metadataAi.approveAll());
      bulkAction = null;
      if (count) {
        void undo.refresh();
        if (!clear) {
          await refreshCatalogue().catch((error) =>
            toasts.show(`Metadata saved. Could not refresh the catalogue: ${String(error)}`),
          );
        }
      }
      const label = `${count} ${count === 1 ? 'track' : 'tracks'}`;
      toasts.show(
        clear ? `Removed ${label} from the queue.` : `Applied AI metadata to ${label}.`,
        'info',
      );
    });
  }
</script>

{#snippet currentMetadata(job: MetadataJob)}
  {@const meta = job.track.metadata}
  {@const fields = meta?.extractionId ? meta : undefined}
  <dl class="grid gap-2 text-xs sm:grid-cols-3">
    {#each [['Title', job.track.title, meta?.manual.titles, fields?.titles?.length], ['Artist', job.track.artist || 'Unknown Artist', meta?.manual.artists, fields?.artists?.length], ['Album', job.track.album || '—', meta?.manual.album, undefined]] as [label, value, manual, ai] (label)}
      <div class="min-w-0">
        <dt class="text-zinc-400">{label} · {manual ? 'Manual' : ai != null ? 'AI' : 'YouTube'}</dt>
        <dd class="mt-1 wrap-anywhere text-zinc-200">{value}</dd>
      </div>
    {/each}
  </dl>
{/snippet}

{#snippet chip(label: string, selected: boolean, onclick: () => void)}
  <button
    class="min-h-10 rounded-full border px-3 text-sm {selected
      ? 'border-emerald-400/30 bg-emerald-400/10 text-emerald-300'
      : 'border-zinc-800 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
    aria-pressed={selected}
    {onclick}>{label}</button
  >
{/snippet}

{#if native}
  <div class="min-w-0 space-y-4">
    {#if settings}
      {#key settings.configuration.openAiAuth}
        <div id="model"><MetadataModelSettings
          configuration={settings.configuration}
          onsaved={() => void loadSettings()}
        /></div>
      {/key}
      {#if connectionMessage}
        <div
          class="flex flex-wrap items-center gap-3 rounded-xl border border-amber-400/20 bg-amber-400/5 p-3 text-sm text-amber-200"
          role="status"
        >
          {connectionMessage}
          {#if settings.paused}
            <button
              class="button-secondary"
              disabled={!!mutation}
              onclick={() => void act('resume', metadataAi.resume)}>Resume queue</button
            >
          {/if}
          <a href="#ai-metadata-settings" class="min-h-9 content-center underline">Open AI metadata settings</a>
        </div>
      {:else if retryAt}
        <p
          class="rounded-xl border border-amber-400/20 bg-amber-400/5 p-3 text-sm text-amber-200"
          role="status"
        >
          Extraction will retry automatically after
          <time datetime={new Date(retryAt).toISOString()}
            >{new Date(retryAt).toLocaleString('en-US')}</time
          >.
        </p>
      {/if}
    {/if}
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap gap-2" aria-label="Metadata categories" role="group">
        {#each categories as item (item.id)}
          {@render chip(item.name, category.id === item.id, () => navigate(item.id))}
        {/each}
      </div>
      <button
        class="button-secondary"
        disabled={!!mutation || (category.id === 'extracted' && query?.group === 'extracted' && jobs.metadata?.actionable === 0)}
        onclick={() => (deletingHistory = true)}
      >Delete extracted metadata history</button>
    </div>
    <div class="flex flex-wrap items-center gap-2">
      {#key category.id}
        <SearchField
          bind:value={
            () => view.search,
            (search) => {
              view.search = search;
              resetPageScroll(page.url);
            }
          }
          label="Search metadata tracks"
          maxlength={200}
        />
      {/key}
      {#if category.id === 'queue'}
        <button
          type="button"
          class="button-secondary shrink-0"
          title="Retry all failed extractions, including tracks outside the search results"
          disabled={!!mutation || query?.group !== 'queue' || !jobs.metadata?.failed}
          onclick={retryFailed}
        >Retry all</button>
      {/if}
      {#if category.id !== 'extracted'}
        <button
          type="button"
          class="button-secondary shrink-0"
          disabled={!!mutation || !jobs.metadata?.actionable}
          onclick={() => (bulkAction = category.id === 'queue' ? 'clear' : 'confirm')}
          >{category.id === 'queue' ? 'Clear queue' : 'Confirm all'}</button
        >
      {/if}
    </div>
    {#if jobs.error}
      <div
        class="sticky top-[var(--page-header-height,0px)] z-20 flex flex-wrap items-center gap-3 bg-zinc-950 py-2"
        role="status"
      >
        <p class="text-sm text-amber-300">{jobs.error}</p>
        <button class="button-secondary" onclick={() => jobs.retry()}>Retry loading tracks</button
        >
      </div>
    {/if}
    <!-- Keep the viewport anchored while the next category replaces the virtual list. -->
    <section class="min-w-0" aria-label={category.name} aria-busy={jobs.pending}
      style:min-height={query?.group !== category.id || (jobs.total === null && !jobs.error)
        ? 'calc(100dvh + ' + pageMemory.get(page.url.pathname + page.url.search).scroll + 'px)'
        : undefined}>
      {#if query?.group === category.id && jobs.total}
        <VirtualList
          source={jobs}
          {rowHeight}
          pageScroll
          label={`${category.name} tracks`}
          getKey={(job) => job.track.id}
        >
          {#snippet children(job)}
            {@const id = job.track.youtubeId}
            {@const token = job.token}
            {@const editSource = { new: 'New', youtube: 'YouTube', ai: 'AI', user: 'User' }[
              job.editState
            ]}
            <article
              class="flex h-[calc(100%-0.375rem)] min-w-0 flex-col justify-center gap-1 border border-zinc-800 px-2 sm:flex-row sm:items-center sm:gap-3 sm:px-3"
            >
              <div class="flex min-w-0 flex-1 items-center gap-2">
                <TrackCover track={job.track} hasLocalCover={job.hasLocalCover} size="sm" />
                <div class="min-w-0">
                  <p class="truncate text-sm font-medium" title={job.track.title}>
                    {job.track.title}
                  </p>
                  <p class="truncate text-xs text-zinc-400">
                    {job.track.artist || 'Unknown Artist'} · {job.status === 'queued' && job.error
                      ? 'Waiting to retry'
                      : labels[job.status]} · {editSource}
                  </p>
                  {#if job.error}
                    {@const message = jobErrorMessage(job.error)}
                    <p class="truncate text-xs text-amber-300" title={message}>{message}</p>
                  {/if}
                </div>
              </div>
              <div class="flex min-w-0 shrink-0 flex-wrap items-center gap-1 sm:gap-2">
                {#if (job.proposal && job.status === 'ready') || (job.track.metadata && job.status === 'extracted')}
                  <button
                    class="button-secondary min-h-9 px-2 text-xs sm:px-3"
                    data-row-focus
                    onclick={() => {
                      if (job.status === 'ready') reviewJob = job;
                      else extractedJob = job;
                    }}
                  >
                    {job.status === 'ready'
                      ? 'Review suggested metadata'
                      : 'View extracted metadata'}
                  </button>
                {/if}
                <button
                  class="button-secondary min-h-9 px-2 text-xs sm:px-3"
                  disabled={!id}
                  onclick={() => (usageTrack = job.track)}>Track usage</button
                >
                {#if id && job.status === 'failed'}
                  <button
                    class="button-secondary min-h-9 px-2 text-xs sm:px-3"
                    disabled={!!mutation}
                    onclick={() => void act(id, () => metadataAi.enqueue(id, job.replaceEdits))}
                    >Retry</button
                  >
                {/if}
                {#if id && token && (job.status === 'queued' || job.status === 'failed')}
                  <button
                    class="button-secondary min-h-9 px-2 text-xs sm:px-3"
                    disabled={!!mutation}
                    onclick={() => void act(id, () => metadataAi.removeJob(id, token))}
                    >Remove from queue</button
                  >
                {/if}
              </div>
            </article>
          {/snippet}
        </VirtualList>
      {:else if !jobs.error}
        <p role="status" class="text-sm text-zinc-400">
          {query?.group !== category.id || jobs.total === null
            ? 'Loading tracks…'
            : view.search
              ? 'No matching tracks.'
              : category.empty}
        </p>
      {/if}
    </section>
  </div>
{:else}
  <p class="text-sm text-zinc-400">Metadata Manager is available in the desktop app.</p>
{/if}

{#if usageTrack?.youtubeId}
  <Modal title="Track usage" width="2xl" onclose={() => (usageTrack = undefined)}>
    <h3 class="mb-3 font-medium wrap-anywhere">{usageTrack.title}</h3>
    <MetadataUsageHistory
      {revision}
      trackId={usageTrack.youtubeId}
      chatGptConnected={settings?.chatGpt.connected ?? false}
    />
  </Modal>
{/if}

{#if extractedJob?.track.metadata}
  <Modal title="Extracted metadata" width="2xl" onclose={() => (extractedJob = undefined)}>
    <div class="space-y-4">
      {@render currentMetadata(extractedJob)}
      <MetadataProposal fields={extractedJob.track.metadata} />
    </div>
  </Modal>
{/if}

{#if deletingHistory}
  <Modal
    title="Delete extracted metadata history?"
    descriptionId={bulkDescriptionId}
    busy={!!mutation}
    onclose={() => (deletingHistory = false)}
  >
    <p id={bulkDescriptionId} class="text-sm text-zinc-300">
      Clear the Extracted list for all tracks, including those outside your search.
      Applied metadata, usage records and pending jobs are kept. This cannot be undone.
    </p>
    <div class="mt-4 flex flex-wrap justify-end gap-2">
      <button class="button-secondary" data-initial-focus disabled={!!mutation}
        onclick={() => (deletingHistory = false)}>Cancel</button>
      <button class="button-primary" disabled={!!mutation}
        onclick={() => void deleteHistory()}>Delete history</button>
    </div>
  </Modal>
{/if}

{#if bulkAction}
  {@const clear = bulkAction === 'clear'}
  <Modal
    title={clear ? 'Clear metadata queue?' : 'Confirm all AI metadata?'}
    descriptionId={bulkDescriptionId}
    busy={!!mutation}
    onclose={() => (bulkAction = null)}
  >
    <p id={bulkDescriptionId} class="text-sm text-zinc-300">
      {clear
        ? 'Remove all queued jobs, including jobs outside your search. Any current Collections scan will stop adding jobs. Extractions in progress will continue.'
        : 'Apply every suggestion awaiting confirmation, including tracks outside your search. Suggested values may replace previous manual edits.'}
      You can undo this in Settings.
    </p>
    <div class="mt-4 flex flex-wrap justify-end gap-2">
      <button
        type="button"
        class="button-secondary"
        data-initial-focus
        disabled={!!mutation}
        onclick={() => (bulkAction = null)}>Cancel</button
      >
      <button
        type="button"
        class="button-primary"
        disabled={!!mutation}
        onclick={() => void applyBulkAction()}>{clear ? 'Clear queue' : 'Confirm all'}</button
      >
    </div>
  </Modal>
{/if}

{#if reviewJob}
  {@const job = reviewJob}
  {@const id = job.track.youtubeId}
  {@const token = job.token}
  {@const proposal = job.proposal}
  {@const heading = 'Review suggested metadata'}
  <Drawer
    label={heading}
    {heading}
    busy={!!mutation}
    onclose={() => (reviewJob = undefined)}
    fallbackFocus={'[aria-label="Search metadata tracks"]'}
  >
    <div class="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
      {@render currentMetadata(job)}
      {#if id && token && proposal && job.status === 'ready'}
        {#key token}
          <MetadataReview
            {proposal}
            busy={!!mutation}
            onapply={(edits) => void act(id, () => approve(id, token, job.replaceEdits, edits))}
            ondismiss={() => void act(id, () => metadataAi.dismiss(id, token))}
            onreextract={() => void act(id, () => metadataAi.enqueue(id, job.replaceEdits))}
          />
        {/key}
      {/if}
    </div>
  </Drawer>
{/if}
