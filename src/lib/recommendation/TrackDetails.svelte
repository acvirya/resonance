<script lang="ts">
  import { Pencil } from 'lucide-svelte';
  import ListeningStats from '$lib/events/ListeningStats.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { editor } from '$lib/stores/editor.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import Modal from '$lib/components/Modal.svelte';
  import type { Track } from '$lib/types/music';

  type Tag = { label: string; tier: 'primary' | 'secondary' };
  type Tags = { genres: Tag[]; moods: Tag[] };
  const vocalLabels = { present: 'Present', instrumental: 'Instrumental', unknown: 'Unknown' };
  type Details = { arousal: number; vocalPresence: keyof typeof vocalLabels; tags: Tags | null };
  let { track, onclose }: { track: Track; onclose: () => void } = $props();
  const displayTrack = $derived(library.snapshot(track));
  let details = $state<Details | null>();
  let error = $state('');

  $effect(() => {
    const youtubeId = track.youtubeId;
    error = '';
    if (!isTauri() || !youtubeId) { details = null; return; }
    details = undefined;
    let active = true;
    void invoke<Details | null>('recommendation_track_details', { youtubeId })
      .then((saved) => { if (active) details = saved; })
      .catch((failure) => { if (active) error = String(failure); });
    return () => { active = false; };
  });
</script>

{#snippet tagsByTier(category: string, values: Tag[])}
  <section class="space-y-2" aria-label={category}>
    <h3 class="font-medium text-zinc-100">{category}</h3>
    {#if values.length}
      <dl class="space-y-2 text-sm">
        {#each [{ key: 'primary', label: 'Primary' }, { key: 'secondary', label: 'Secondary' }] as tier (tier.key)}
          {@const matching = values.filter((tag) => tag.tier === tier.key)}
          {#if matching.length}
            <div class="flex flex-wrap items-baseline gap-2">
              <dt class="min-w-20 text-zinc-400">{tier.label}</dt>
              <dd>
                <ul class="flex flex-wrap gap-1.5" aria-label={`${tier.label} ${category.toLowerCase()}`}>
                  {#each matching as tag (tag.label)}
                    <li class="rounded-md bg-zinc-800 px-2 py-1 text-zinc-200">{tag.label}</li>
                  {/each}
                </ul>
              </dd>
            </div>
          {/if}
        {/each}
      </dl>
    {:else}
      <p class="text-sm text-zinc-400">No {category.toLowerCase()} met the duration threshold.</p>
    {/if}
  </section>
{/snippet}

<Modal title="Track details" width="2xl" {onclose}>
  {#snippet actions()}
    {#if library.isInLibrary(track)}
      <button type="button" class="icon-button shrink-0" aria-label="Edit metadata"
        onclick={() => {
          if (!library.isInLibrary(track)) return;
          editor.track = library.snapshot(track);
          onclose();
        }}>
        <Pencil class="size-4" aria-hidden="true" />
      </button>
    {/if}
  {/snippet}
  <div class="space-y-5">
    <div>
      <p class="break-words font-semibold text-zinc-100">{preferences.displayTitle(displayTrack)}</p>
      <p class="break-words text-sm text-zinc-400">
        {displayTrack.artist?.trim() || 'Unknown Artist'}{displayTrack.album ? ' \u2022 ' + displayTrack.album : ''}
      </p>
    </div>
    {#if error}
      <p class="break-words text-sm text-red-400" role="status">Could not load audio analysis. {error}</p>
    {:else if details === undefined}
      <p class="text-sm text-zinc-400" role="status">Loading audio analysis…</p>
    {:else if details === null}
      <p class="text-sm text-zinc-400" role="status">Audio analysis is not available for this track yet.</p>
    {:else}
      {#if details.tags}
        {@render tagsByTier('Genre', details.tags.genres)}
      {:else}
        <p class="text-sm text-zinc-400">Genre and mood tags are not available yet.</p>
      {/if}
      {#if details.tags}
        {@render tagsByTier('Mood', details.tags.moods)}
      {/if}
      <section class="space-y-2" aria-label="Miscellaneous">
        <h3 class="font-medium text-zinc-100">Miscellaneous</h3>
        <dl class="space-y-2 text-sm" aria-label="Audio characteristics">
          <div class="flex gap-3">
            <dt class="min-w-32 text-zinc-400">Vocal Presence</dt>
            <dd>{vocalLabels[details.vocalPresence]}</dd>
          </div>
          <div class="flex gap-3">
            <dt class="min-w-32 text-zinc-400">Arousal Level</dt>
            <dd>{details.arousal.toFixed(1)} / 9</dd>
          </div>
        </dl>
      </section>
    {/if}
    {#if isTauri() && track.youtubeId}
      <section class="space-y-2" aria-label="Playing statistics">
        <h3 class="font-medium">Playing statistics</h3>
        {#key track.youtubeId}<ListeningStats youtubeId={track.youtubeId} summary />{/key}
      </section>
    {/if}
  </div>
</Modal>
