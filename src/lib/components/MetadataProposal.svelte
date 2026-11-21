<script lang="ts">
  import { openUrl } from '@tauri-apps/plugin-opener';
  import {
    metadataClaimLabels,
    metadataFieldStatus,
    metadataReleaseLabels,
  } from '$lib/services/metadata-fields';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataClaim, MetadataProposal } from '$lib/types/metadata-ai';

  let { proposal, showFields = true }: { proposal: MetadataProposal; showFields?: boolean } =
    $props();
  let fields = $derived(proposal.fields);
  let values = $derived([
    { key: 'title', label: 'Music title', value: fields.title },
    {
      key: 'alternativeTitles',
      label: 'Alternative titles',
      value: fields.alternativeTitles.join(' · '),
    },
    { key: 'versionLabel', label: 'Version', value: fields.versionLabel },
    {
      key: 'artists',
      label: 'Artist credits',
      value:
        fields.artists
          ?.map(({ name, aliases, role }) => `${name} (${[role, ...aliases].join(', ')})`)
          .join(' · ') || (fields.artists?.length === 0 ? 'None' : ''),
    },
    { key: 'artistGroups', label: 'Groups', value: fields.artistGroups?.join(' · ') },
    { key: 'album', label: 'Release title', value: fields.album },
    {
      key: 'releaseType',
      label: 'Release type',
      value: fields.releaseType && metadataReleaseLabels[fields.releaseType],
    },
    {
      key: 'alternativeAlbumTitles',
      label: 'Alternative release titles',
      value: fields.alternativeAlbumTitles.join(' · '),
    },
    { key: 'releaseYear', label: 'Release year', value: fields.releaseYear },
    {
      key: 'isCover',
      label: 'Recording',
      value: fields.isCover === null ? null : fields.isCover ? 'Cover' : 'Original',
    },
    {
      key: 'isInstrumental',
      label: 'Vocals',
      value:
        fields.isInstrumental === null ? null : fields.isInstrumental ? 'Instrumental' : 'Vocals',
    },
  ] as const);

  const relationships = {
    exact_recording: 'Exact recording',
    same_work_different_recording: 'Same work, different recording',
    different_work: 'Different work',
    unknown: 'Recording unconfirmed',
  } as const;

  function claimText(key: keyof typeof proposal.fields, value: MetadataClaim['value']) {
    if (typeof value === 'object') {
      const roles = {
        credited: 'credited',
        vocal: 'vocal',
        instrumental: 'instrumental performer',
      };
      return `${value.name} (${roles[value.role]})`;
    }
    if (typeof value === 'boolean') {
      if (key === 'isCover') return value ? 'Cover' : 'Original';
      return value ? 'Instrumental' : 'With vocals';
    }
    if (key === 'releaseType')
      return metadataReleaseLabels[value as keyof typeof metadataReleaseLabels];
    return value;
  }

  function open(url: string) {
    if (/^https?:\/\//i.test(url)) void openUrl(url).catch((error) => toasts.show(error));
  }
</script>

{#if showFields && proposal.videoOnly}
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
      <dd class="wrap-anywhere">
        {fields.artists?.map((artist) => artist.name).join(', ') || '—'}
      </dd>
    </div>
    {#if fields.contextDescription}
      <div class="min-w-0 sm:col-span-2">
        <dt class="text-zinc-400">Context description</dt>
        <dd class="wrap-anywhere whitespace-pre-line">{fields.contextDescription}</dd>
      </div>
    {/if}
  </dl>
{:else if showFields}
  <dl class="grid min-w-0 gap-x-6 gap-y-2 sm:grid-cols-2">
    {#each values as { key, label, value } (key)}
      {#if value}
        <div class="min-w-0">
          <dt class="text-zinc-400">{label} · {metadataFieldStatus(proposal, key)}</dt>
          <dd class="wrap-anywhere">
            {value}
            {#if proposal.evidence[key]?.length}
              <span class="text-xs text-zinc-400">[{proposal.evidence[key]?.join(', ')}]</span>
            {/if}
          </dd>
        </div>
      {/if}
    {/each}
  </dl>
{/if}
{#if proposal.provenance}
  <details class="space-y-3 rounded-lg border border-zinc-800 px-3 py-2">
    <summary class="cursor-pointer text-sm font-medium">Evidence by value</summary>
    <dl class="grid min-w-0 gap-3 sm:grid-cols-2">
      {#each values as { key, label } (key)}
        {@const field = proposal.provenance[key]}
        {#if field && (field.claims.length || field.partial)}
          <div class="min-w-0 space-y-1">
            <dt class="text-sm text-zinc-300">
              {label}{field.partial ? ' · Incomplete evidence' : ''}
            </dt>
            {#each field.claims as claim}
              <dd class="text-sm wrap-anywhere">
                {claimText(key, claim.value)}
                <span class="text-xs text-zinc-400">
                  · {metadataClaimLabels[claim.status]} [{claim.sources.join(', ')}]
                  {#if claim.opposingSources?.length}
                    · Opposing evidence [{claim.opposingSources.join(', ')}]
                  {/if}
                </span>
                {#if claim.aliases?.length}
                  <ul class="space-y-1 pl-3">
                    {#each claim.aliases as alias}
                      <li>
                        {alias.value}
                        <span class="text-xs text-zinc-400">
                          · {metadataClaimLabels[alias.status]} [{alias.sources.join(', ')}]
                        </span>
                      </li>
                    {/each}
                  </ul>
                {/if}
              </dd>
            {/each}
          </div>
        {/if}
      {/each}
    </dl>
  </details>
{/if}
{#if proposal.sources.length}
  <div class="space-y-2 border-t border-zinc-800 pt-3">
    <h3 class="text-sm font-medium">{proposal.videoOnly ? 'Source video' : 'Sources'}</h3>
    {#each proposal.sources as source (source.id)}
      {@const relationship = proposal.recording?.sources[source.id]?.relationship}
      <details class="rounded-lg bg-zinc-900 px-3 py-2">
        <summary class="cursor-pointer wrap-anywhere text-zinc-300">
          [{source.id}] {source.title || source.url}
          {#if relationship}<span class="text-xs text-zinc-400">
              · {relationships[relationship]}</span
            >{/if}
        </summary>
        {#if source.text}<p
            class="mt-2 max-h-48 overflow-y-auto wrap-anywhere whitespace-pre-line text-zinc-400"
          >
            {source.text}
          </p>{/if}
        <button class="min-h-11 text-emerald-300 hover:underline" onclick={() => open(source.url)}>
          Open source {source.id}
        </button>
      </details>
    {/each}
  </div>
{/if}
