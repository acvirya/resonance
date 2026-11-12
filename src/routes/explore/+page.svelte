<script lang="ts">
  import { toasts } from '$lib/stores/toasts.svelte';
  import { online } from '$lib/stores/online.svelte';
  import { downloads } from '$lib/stores/downloads.svelte';
  import SearchField from '$lib/components/SearchField.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import { Search } from 'lucide-svelte';
  import TrackTable from '$lib/components/TrackTable.svelte';
  import type { Track } from '$lib/types/music';
  let query = $state('');
  async function download(track: Track) {
    try {
      await downloads.start(track);
    } catch (error) {
      toasts.show(error);
    }
  }
</script>

<div class="page-content">
  <header>
    <p class="mb-2 text-xs font-medium tracking-widest text-emerald-400 uppercase">
      Discover something new
    </p>
    <h2 class="page-heading">Explore</h2>
    <p class="page-description">
      Temukan musik dari YouTube dan YouTube Music. Cari, dengarkan, dan simpan lagu favorit Anda.
    </p>
  </header>
  <form
    class="flex flex-col gap-3 sm:flex-row"
    onsubmit={(e) => {
      e.preventDefault();
      void online.search(query);
    }}
  >
    <SearchField
      bind:value={query}
      label="Search online"
      placeholder="Cari lagu atau artis…"
      maxlength={500}
    />
    <button class="button-primary min-h-12" disabled={online.loading || !query.trim()}
      ><Search class="h-4 w-4" />{online.loading ? 'Searching...' : 'Search'}</button
    >
  </form>
  {#if online.loading}<p role="status" class="text-sm text-emerald-400">
      Mencari di YouTube dan YouTube Music…
    </p>{/if}
  {#if online.results.length}
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h3 class="text-sm font-medium text-zinc-400">{online.results.length} hasil pencarian</h3>
    </div>
    <TrackTable
      tracks={online.results}
      resetKey={online.resultVersion}
      onDownload={(track) => void download(track)}
    />
  {:else if online.searched && !online.loading && !online.error}
    <EmptyState
      title="Tidak ada hasil ditemukan"
      description="Coba judul lagu, artis, atau kata kunci yang berbeda."
    />
  {:else if !online.searched}
    <EmptyState
      title="Musik berikutnya menanti Anda"
      description="Satu pencarian untuk dua katalog. Mulai dengan nama artis atau lagu yang ingin Anda dengar."
    />
  {/if}
  {#if downloads.jobs.length}
    <section aria-label="Downloads" class="panel space-y-4">
      <h3 class="text-sm font-semibold">Downloads</h3>
      {#each downloads.jobs as job (job.jobId)}
        <div class="min-w-0 space-y-2 rounded-xl bg-zinc-950/70 p-3 text-sm">
          <div class="flex items-start justify-between gap-3">
            <div class="min-w-0 flex-1">
              <p class="truncate font-medium">{job.title}</p>
              <p class="mt-1 text-xs text-zinc-400">
                {job.stage}
                {job.percent === null ? '' : `${job.percent.toFixed(0)}%`}
              </p>
            </div>
            {#if ['queued', 'downloading', 'retrying', 'converting', 'saving'].includes(job.stage)}<button
                onclick={() => void downloads.cancel(job.jobId)}
                class="min-h-11 shrink-0 rounded-lg px-2 text-xs text-rose-400"
                >Cancel download</button
              >{/if}
          </div>
          {#if job.percent !== null}<progress
              aria-label={`Download progress for ${job.title}`}
              max="100"
              value={job.percent}
              class="h-1.5 w-full overflow-hidden rounded-full accent-emerald-400"
            ></progress>{/if}
        </div>
      {/each}
    </section>
  {/if}
</div>
