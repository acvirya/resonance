<script lang="ts">
  import type { MetadataDraft } from '$lib/services/metadata-fields';

  let { draft = $bindable(), editAlbum = false }: { draft: MetadataDraft; editAlbum?: boolean } =
    $props();
  const control =
    'min-h-11 w-full min-w-0 rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-white';
</script>

<div class="grid min-w-0 gap-3">
  <fieldset class="min-w-0 space-y-2 rounded-lg border border-zinc-700 px-3 pb-3">
    <legend class="px-1 text-sm font-medium text-zinc-200">Titles by language</legend>
    {#each draft.titles as title, index}
      <div class="grid min-w-0 items-end gap-2 sm:grid-cols-[minmax(0,2fr)_minmax(0,1fr)_auto]">
        <label class="grid min-w-0 gap-1">
          <span class="text-sm text-zinc-200">{index === 0 ? 'Title' : `Title ${index + 1}`}</span>
          <input
            data-initial-focus={index === 0 ? '' : undefined}
            class={control}
            maxlength="240"
            bind:value={title.name}
          />
        </label>
        <label class="grid min-w-0 gap-1">
          <span class="text-sm text-zinc-200">Language {index + 1}</span>
          <input
            class={control}
            maxlength="60"
            placeholder="unknown"
            bind:value={title.textLanguage}
          />
        </label>
        <button
          type="button"
          class="button-secondary justify-self-start"
          aria-label={`Remove title ${index + 1}`}
          onclick={() => draft.titles.splice(index, 1)}
        >
          Remove
        </button>
      </div>
    {/each}
    <button
      type="button"
      class="button-secondary"
      disabled={draft.titles.length >= 20}
      onclick={() => draft.titles.push({ name: '', textLanguage: '' })}>Add title</button
    >
  </fieldset>

  <fieldset class="min-w-0 space-y-2 rounded-lg border border-zinc-700 px-3 pb-3">
    <legend class="px-1 text-sm font-medium text-zinc-200">Artists</legend>
    {#each draft.artists as artist, index}
      <div class="grid min-w-0 items-end gap-2 sm:grid-cols-[minmax(0,1fr)_auto]">
        <label class="grid min-w-0 gap-1">
          <span class="text-sm text-zinc-200">{index === 0 ? 'Artist' : `Artist ${index + 1}`}</span
          >
          <input class={control} maxlength="120" bind:value={artist.name} />
        </label>
        <button
          class="button-secondary justify-self-start"
          type="button"
          aria-label={`Remove artist ${index + 1}`}
          onclick={() => draft.artists.splice(index, 1)}
        >
          Remove
        </button>
      </div>
    {/each}
    <button
      type="button"
      class="button-secondary"
      disabled={draft.artists.length >= 30}
      onclick={() => draft.artists.push({ name: '' })}>Add artist</button
    >
  </fieldset>

  {#if editAlbum}
    <label class="grid min-w-0 gap-1">
      <span class="text-sm text-zinc-200">Album</span>
      <input class={control} maxlength="240" bind:value={draft.album} />
    </label>
  {/if}

  <label class="grid min-w-0 gap-1">
    <span class="text-sm text-zinc-200">Context description</span>
    <textarea class={control} rows="3" maxlength="4000" bind:value={draft.contextDescription}
    ></textarea>
  </label>
</div>
