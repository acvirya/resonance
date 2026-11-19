<script lang="ts">
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { metadataFieldStatus } from '$lib/services/metadata-fields';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataProposal } from '$lib/types/metadata-ai';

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
      label: 'Performers',
      value:
        fields.artists
          ?.map(({ name, aliases, role }) => `${name} (${[role, ...aliases].join(', ')})`)
          .join(' · ') || (fields.artists?.length === 0 ? 'None' : ''),
    },
    { key: 'artistGroups', label: 'Groups', value: fields.artistGroups?.join(' · ') },
    { key: 'album', label: 'Album', value: fields.album },
    {
      key: 'alternativeAlbumTitles',
      label: 'Alternative albums',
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

  function open(url: string) {
    if (/^https?:\/\//i.test(url)) void openUrl(url).catch((error) => toasts.show(error));
  }
</script>

{#if showFields}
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
{#if proposal.sources.length}
  <div class="space-y-2 border-t border-zinc-800 pt-3">
    <h3 class="text-sm font-medium">Sources</h3>
    {#each proposal.sources as source (source.id)}
      <details class="rounded-lg bg-zinc-900 px-3 py-2">
        <summary class="cursor-pointer wrap-anywhere text-zinc-300"
          >[{source.id}] {source.title || source.url}</summary
        >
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
