<script lang="ts">
  import CollectionPage from '$lib/components/CollectionPage.svelte';
  import MetadataManager from '$lib/components/MetadataManager.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import { page } from '$app/state';

  let showMetadata = $derived(page.url.searchParams.get('tab') === 'metadata');
</script>

<div class="page-content">
  <PageHeader title="Collections">
    <nav aria-label="Collections views" class="flex flex-wrap gap-2">
      {#each [{ label: 'All Collections', href: '/collections', active: !showMetadata }, { label: 'Metadata Manager', href: '/collections?tab=metadata', active: showMetadata }] as view (view.href)}
        <a
          href={view.href}
          aria-current={view.active ? 'page' : undefined}
          class="inline-flex min-h-11 items-center rounded-full border px-4 text-sm font-medium transition-colors {view.active
            ? 'border-emerald-400/30 bg-emerald-400/10 text-emerald-300'
            : 'border-zinc-800 bg-zinc-900/50 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
          >{view.label}</a
        >
      {/each}
    </nav>
  </PageHeader>
  {#if showMetadata}
    <MetadataManager />
  {:else}
    <CollectionPage embedded />
  {/if}
</div>
