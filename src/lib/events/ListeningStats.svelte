<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { eventHistory } from './history';

  type Totals = {
    playStarts: number;
    listenedMs: number;
    naturalCompletions: number;
    manualSkips: number;
    uniqueTracks: number;
  };

  type Statistics = {
    lastSevenDays: Totals;
    lastThirtyDays: Totals;
    lifetime: Totals;
    verifiedAt: number | null;
    maintenanceError: string | null;
  };

  let { youtubeId = null, summary = false }: { youtubeId?: string | null; summary?: boolean } = $props();
  let stats = $state<Statistics>();
  let error = $state('');
  let loading = $state(false);
  const count = new Intl.NumberFormat();

  onMount(() => {
    void refresh();
  });

  async function refresh() {
    loading = true;
    error = '';
    try {
      await eventHistory.flush();
      stats = await invoke<Statistics>('listening_statistics', { youtubeId });
    } catch (failure) {
      error = String(failure);
    } finally {
      loading = false;
    }
  }

  function listeningTime(ms: number) {
    const minutes = Math.floor(ms / 60_000);
    if (minutes >= 60) return `${count.format(Math.floor(minutes / 60))}h ${minutes % 60}m`;
    return `${minutes}m ${Math.floor(ms / 1_000) % 60}s`;
  }
</script>

{#if error}
  <p class="text-sm text-red-400" role="status">Could not load listening statistics. {error}</p>
{:else if stats && summary}
  <dl class="space-y-2 text-sm">
    <div class="flex gap-3"><dt class="min-w-32 text-zinc-400">Plays</dt><dd>{count.format(stats.lifetime.playStarts)}</dd></div>
    <div class="flex gap-3"><dt class="min-w-32 text-zinc-400">Time listened</dt><dd>{listeningTime(stats.lifetime.listenedMs)}</dd></div>
    <div class="flex gap-3"><dt class="min-w-32 text-zinc-400">Skipped with Next</dt><dd>{count.format(stats.lifetime.manualSkips)}</dd></div>
  </dl>
{:else if stats}
  {#if !stats.verifiedAt}<p class="text-sm text-zinc-400" role="status">Listening history is being verified.</p>{/if}
  {#if stats.maintenanceError}<p class="text-sm text-amber-300" role="status">History maintenance is paused. {stats.maintenanceError}</p>{/if}
  <dl aria-label="Listening periods" class="grid gap-4 xl:grid-cols-3">
    {#each [{ label: 'Last 7 days', totals: stats.lastSevenDays }, { label: 'Last 30 days', totals: stats.lastThirtyDays }, { label: 'All time', totals: stats.lifetime }] as { label, totals } (label)}
      <div class="space-y-2 border-l border-zinc-700 pl-3">
        <dt class="font-medium text-zinc-100">{label}</dt>
        <dd class="grid grid-cols-2 gap-x-2 gap-y-1 text-sm text-zinc-400">
          <span>Plays</span><span>{count.format(totals.playStarts)}</span>
          <span>Time listened</span><span>{listeningTime(totals.listenedMs)}</span>
          <span>Completed</span><span>{count.format(totals.naturalCompletions)}</span>
          <span>Skipped with Next</span><span>{count.format(totals.manualSkips)}</span>
          {#if !youtubeId}<span>Unique tracks</span><span>{count.format(totals.uniqueTracks)}</span>{/if}
        </dd>
      </div>
    {/each}
  </dl>
{:else}
  <p class="text-sm text-zinc-400" role="status">Loading listening statistics…</p>
{/if}
{#if !summary}
<button type="button" class="mt-4 text-sm font-medium text-emerald-400 hover:underline disabled:opacity-50" disabled={loading} onclick={refresh}>
  Refresh statistics
</button>

{/if}
