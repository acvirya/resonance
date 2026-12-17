<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import Modal from '$lib/components/Modal.svelte';
  import type { Track } from '$lib/types/music';

  type Tag = { label: string; tier: 'primary' | 'secondary' };
  type Tags = { genres: Tag[]; moods: Tag[] };
  const vocalLabels = { present: 'Present', instrumental: 'Instrumental', unknown: 'Unknown' };
  type Details = { arousal: number; vocalPresence: keyof typeof vocalLabels; tags: Tags | null };
  let { track, onclose }: { track: Track; onclose: () => void } = $props();
  let details = $state<Details | null>();
  let error = $state('');

  onMount(() => {
    void invoke<Details | null>('recommendation_track_details', { youtubeId: track.youtubeId })
      .then((saved) => { details = saved; })
      .catch((failure) => { error = String(failure); });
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
  <div class="space-y-5">
    <div>
      <p class="break-words font-semibold text-zinc-100">{track.title}</p>
      <p class="break-words text-sm text-zinc-400">{track.artist || 'Unknown Artist'}</p>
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
      <dl class="flex flex-wrap gap-x-8 gap-y-3 text-sm" aria-label="Audio characteristics">
        <div>
          <dt class="text-zinc-400">Vocal Presence</dt>
          <dd class="text-zinc-100">{vocalLabels[details.vocalPresence]}</dd>
        </div>
        <div>
          <dt class="text-zinc-400">Arousal Level</dt>
          <dd class="text-zinc-100">{details.arousal.toFixed(1)} / 9</dd>
        </div>
      </dl>
      {#if details.tags}
        {@render tagsByTier('Mood', details.tags.moods)}
      {/if}
    {/if}
  </div>
</Modal>
