<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import Modal from '$lib/components/Modal.svelte';
  import type { Track } from '$lib/types/music';

  type Tag = { label: string; tier: 'primary' | 'secondary' };
  type Tags = { genres: Tag[]; moods: Tag[] };
  let { track, onclose }: { track: Track; onclose: () => void } = $props();
  let tags = $state<Tags | null>();
  let error = $state('');

  onMount(() => {
    void invoke<Tags | null>('recommendation_track_tags', { youtubeId: track.youtubeId })
      .then((saved) => { tags = saved; })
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
      <p class="break-words text-sm text-red-400" role="status">Could not load audio tags. {error}</p>
    {:else if tags === undefined}
      <p class="text-sm text-zinc-400" role="status">Loading audio tags…</p>
    {:else if tags === null}
      <p class="text-sm text-zinc-400" role="status">Audio tags are not available for this track yet.</p>
    {:else}
      {@render tagsByTier('Genre', tags.genres)}
      {@render tagsByTier('Mood', tags.moods)}
    {/if}
  </div>
</Modal>
