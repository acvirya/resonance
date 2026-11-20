<script lang="ts">
  import {
    metadataFieldStatus,
    metadataReleaseLabels,
    type MetadataDraft,
  } from '$lib/services/metadata-fields';
  import type { MetadataFields, MetadataProposal } from '$lib/types/metadata-ai';

  let { draft = $bindable(), proposal }: { draft: MetadataDraft; proposal?: MetadataProposal } =
    $props();
  const uid = $props.id();
  const control =
    'min-h-11 w-full min-w-0 rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-white';
  const choices = [
    { key: 'isCover', label: 'Recording', yes: 'Cover', no: 'Original' },
    { key: 'isInstrumental', label: 'Vocals', yes: 'Instrumental', no: 'With vocals' },
  ] as const;
</script>

{#snippet caption(key: keyof MetadataFields)}
  {#if proposal}
    {@const status = metadataFieldStatus(proposal, key)}
    {@const references = proposal.evidence[key] ?? []}
    <span
      id="{uid}-{key}"
      class="block text-xs {status === 'Matched' || status === 'Verified'
        ? 'text-emerald-300'
        : status !== 'No evidence'
          ? 'text-amber-300'
          : 'text-zinc-400'}"
    >
      {status}{references.length ? ` [${references.join(', ')}]` : ''}
      {#if proposal.provenance?.[key]?.partial}
        · Incomplete evidence{/if}
    </span>
  {/if}
{/snippet}

{#snippet titleField(
  key:
    | 'title'
    | 'alternativeTitles'
    | 'versionLabel'
    | 'album'
    | 'alternativeAlbumTitles'
    | 'artistGroups',
  label: string,
  multiline = false,
)}
  <div class="min-w-0 space-y-1">
    <label for="{uid}-input-{key}" class="block text-sm text-zinc-200">{label}</label>
    {#if multiline}
      <textarea
        id="{uid}-input-{key}"
        aria-describedby={proposal ? `${uid}-${key}` : undefined}
        placeholder="One per line"
        rows="2"
        class={control}
        bind:value={draft[key]}></textarea>
    {:else}
      <input
        id="{uid}-input-{key}"
        aria-describedby={proposal ? `${uid}-${key}` : undefined}
        required={key === 'title' && !proposal}
        maxlength="240"
        class={control}
        bind:value={draft[key]}
      />
    {/if}
    {@render caption(key)}
  </div>
{/snippet}

<div class="grid min-w-0 gap-3 sm:grid-cols-2">
  {@render titleField('title', 'Title')}
  {@render titleField('versionLabel', 'Version')}
  {@render titleField('alternativeTitles', 'Alternative titles', true)}
  {@render titleField('artistGroups', 'Artist groups', true)}
  <fieldset class="min-w-0 space-y-2 rounded-lg border border-zinc-700 px-3 pb-3 sm:col-span-2">
    <legend class="px-1 text-sm font-medium text-zinc-200">Artist credits</legend>
    {@render caption('artists')}
    {#each draft.artists as artist, index}
      <div class="grid min-w-0 gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,0.65fr)_auto]">
        <label class="grid min-w-0 gap-1">
          <span class="text-sm text-zinc-200">{index === 0 ? 'Artist' : `Artist ${index + 1}`}</span
          >
          <input
            class={control}
            maxlength="120"
            required={!!artist.aliases.trim()}
            bind:value={artist.name}
          />
        </label>
        <label class="grid min-w-0 gap-1">
          <span class="text-sm text-zinc-200">Role</span>
          <select bind:value={artist.role} class={control}>
            <option value="credited">Credited artist</option>
            <option value="vocal">Vocal</option>
            <option value="instrumental">Instrumental performer</option>
          </select>
        </label>
        <label class="grid min-w-0 gap-1 sm:col-span-2 sm:row-start-2">
          <span class="text-sm text-zinc-200">Artist aliases</span>
          <textarea rows="2" placeholder="One per line" class={control} bind:value={artist.aliases}
          ></textarea>
        </label>
        <button
          class="button-secondary self-end justify-self-start sm:justify-self-auto"
          type="button"
          aria-label={`Remove artist ${index + 1}`}
          onclick={() => draft.artists.splice(index, 1)}>Remove</button
        >
      </div>
    {/each}
    <button
      type="button"
      class="button-secondary"
      disabled={draft.artists.length >= 30}
      onclick={() => draft.artists.push({ name: '', role: 'credited', aliases: '' })}
      >Add artist</button
    >
  </fieldset>
  {@render titleField('album', 'Release title')}
  <div class="min-w-0 space-y-1">
    <label for="{uid}-input-releaseType" class="block text-sm text-zinc-200">Release type</label>
    <select
      id="{uid}-input-releaseType"
      aria-describedby={proposal ? `${uid}-releaseType` : undefined}
      class={control}
      bind:value={draft.releaseType}
    >
      <option value={null}>Unknown</option>
      {#each Object.entries(metadataReleaseLabels) as [value, label] (value)}
        <option {value}>{label}</option>
      {/each}
    </select>
    {@render caption('releaseType')}
  </div>
  <div class="min-w-0 space-y-1">
    <label for="{uid}-year" class="block text-sm text-zinc-200">Release year</label>
    <input
      id="{uid}-year"
      aria-describedby={proposal ? `${uid}-releaseYear` : undefined}
      type="number"
      min="1877"
      max="2100"
      class={control}
      bind:value={draft.releaseYear}
    />
    {@render caption('releaseYear')}
  </div>
  <div class="sm:col-span-2">
    {@render titleField('alternativeAlbumTitles', 'Alternative release titles', true)}
  </div>
  {#each choices as { key, label, yes, no } (key)}
    <div class="min-w-0 space-y-1">
      <label for="{uid}-input-{key}" class="block text-sm text-zinc-200">{label}</label>
      <select
        id="{uid}-input-{key}"
        aria-describedby={proposal ? `${uid}-${key}` : undefined}
        class={control}
        bind:value={draft[key]}
      >
        <option value={null}>Unknown</option>
        <option value={false}>{no}</option>
        <option value={true}>{yes}</option>
      </select>
      {@render caption(key)}
    </div>
  {/each}
</div>
