<script lang="ts">
  import { page } from '$app/state';
  import { isTauri } from '@tauri-apps/api/core';
  import { ArrowLeft } from 'lucide-svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import GeneralSettings from '$lib/components/settings/GeneralSettings.svelte';
  import StorageSettings from '$lib/components/settings/StorageSettings.svelte';
  import SubscriptionSettings from '$lib/subscriptions/SubscriptionSettings.svelte';
  import RecommendationSettings from '$lib/recommendation/RecommendationSettings.svelte';
  import MetadataSettings from '$lib/components/MetadataSettings.svelte';
  import MetadataManager from '$lib/components/MetadataManager.svelte';
  import EventsLog from '$lib/events/EventsLog.svelte';
  import ErrorLog from '$lib/components/settings/ErrorLog.svelte';
  import { settingsSections } from '$lib/components/settings/sections';
  import { getUiPlatform } from '$lib/platform';

  const platform = getUiPlatform();
  const section = $derived(settingsSections.find((entry) =>
    entry.id === page.params.section &&
    (!('desktop' in entry) || platform === 'desktop') &&
    (!('native' in entry) || isTauri())));
</script>

<div class="page-content">
  <PageHeader title={section?.name ?? 'Settings'}>
    {#snippet leading()}
      <a href="/settings" class="icon-button size-8 shrink-0" aria-label="Back to Settings">
        <ArrowLeft class="size-4" aria-hidden="true" />
      </a>
    {/snippet}
  </PageHeader>
  {#if section?.id === 'general'}
    <GeneralSettings />
  {:else if section?.id === 'storage'}
    <StorageSettings />
  {:else if section?.id === 'subscriptions'}
    <SubscriptionSettings />
  {:else if section?.id === 'recommendation'}
    <RecommendationSettings />
  {:else if section?.id === 'metadata'}
    <div id="ai-metadata-settings" class="scroll-mt-16">
      <MetadataSettings />
    </div>
    <MetadataManager />
  {:else if section?.id === 'events'}
    <EventsLog />
  {:else if section?.id === 'errors'}
    <ErrorLog />
  {:else}
    <p class="text-sm text-zinc-400">This settings page is unavailable on this device.</p>
  {/if}
</div>
