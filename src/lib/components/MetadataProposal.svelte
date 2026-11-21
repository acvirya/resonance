<script lang="ts">
  import type { MetadataFields } from '$lib/types/metadata-ai';

  let { fields }: { fields: MetadataFields } = $props();
</script>

<dl class="grid min-w-0 gap-3 sm:grid-cols-2">
  <div class="min-w-0">
    <dt class="text-zinc-400">Titles</dt>
    {#each fields.titles ?? [] as title}
      <dd class="wrap-anywhere">
        {title.name} <span class="text-xs text-zinc-400">({title.textLanguage})</span>
      </dd>
    {:else}
      <dd class="text-zinc-400">—</dd>
    {/each}
  </div>
  <div class="min-w-0">
    <dt class="text-zinc-400">Artists</dt>
    <dd class="wrap-anywhere">{fields.artists?.join(', ') || '—'}</dd>
  </div>
  {#if fields.contextDescription}
    <div class="min-w-0 sm:col-span-2">
      <dt class="text-zinc-400">Context description</dt>
      <dd class="wrap-anywhere whitespace-pre-line">{fields.contextDescription}</dd>
    </div>
  {/if}
</dl>
