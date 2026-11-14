<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { downloads } from '$lib/stores/downloads.svelte';
  import { library } from '$lib/stores/library.svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { X, RotateCcw, Trash2 } from 'lucide-svelte';
</script>

<div class="page-content">
  <header>
    <h2 class="page-heading">Downloads</h2>
    <p class="page-description">
      {downloads.activeCount} aktif · Maksimal {downloads.concurrency} transfer bersamaan. Antrean tersimpan
      setelah aplikasi ditutup; transfer terputus dimulai ulang saat dilanjutkan.
    </p>
  </header>
  <div class="flex flex-wrap gap-2">
    {#if downloads.hasInterrupted}<button
        class="button-secondary"
        onclick={() => void downloads.resumeInterrupted().catch((error) => toasts.show(error))}
        >Resume interrupted downloads</button
      >{/if}
    <button
      class="button-secondary"
      disabled={!downloads.activeCount}
      onclick={() => void downloads.cancelAll()}>Cancel all downloads</button
    >
    <button
      class="button-secondary"
      disabled={!downloads.jobIds.length}
      onclick={() => downloads.clearHistory()}>Clear download history</button
    >
  </div>
  {#if downloads.jobIds.length}
    <VirtualList
      items={downloads.jobIds}
      rowHeight={120}
      getKey={(id) => id}
      label="Download jobs"
      pageScroll
    >
      {#snippet children(id)}
        {@const job = downloads.getJob(id)}
        <article
          class="flex h-28 min-w-0 items-center gap-3 rounded-xl border border-zinc-800 bg-zinc-900/50 px-3"
        >
          <TrackCover track={job.track} size="md" />
          <div class="min-w-0 flex-1 space-y-2">
            <p class="truncate text-sm font-medium">{job.title}</p>
            <p class="truncate text-xs text-zinc-400" title={job.error}>
              {job.stage}{job.percent === null ? '' : ` · ${job.percent.toFixed(0)}%`}{job.stage ===
              'failed'
                ? ` · ${job.error}`
                : ''}
            </p>
            {#if job.percent !== null}<progress
                aria-label={`Download progress for ${job.title}`}
                max="100"
                value={job.percent}
                class="h-1.5 w-full accent-emerald-400"
              ></progress>{/if}
          </div>
          {#if ['failed', 'cancelled', 'interrupted'].includes(job.stage)}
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
              onclick={() => void library.deleteDownload(job.track)}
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
  {:else}
    <div class="panel space-y-3 text-sm text-zinc-400">
      <p>
        Belum ada antrean download. Download satu lagu melalui menu ⋯, atau seluruh playlist dari
        halaman playlist.
      </p>
      <a class="button-secondary inline-flex" href="/collections">Open Collections</a>
    </div>
  {/if}
</div>
