<script lang="ts">
  import { afterNavigate } from '$app/navigation';
  import { onDestroy, tick } from 'svelte';
  import { page } from '$app/state';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import { isTauri, invoke } from '@tauri-apps/api/core';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import AppUpdates from '$lib/components/AppUpdates.svelte';
  import { updates } from '$lib/stores/app-updates.svelte';
  import GeneralSettings from '$lib/components/settings/GeneralSettings.svelte';
  import StorageSettings from '$lib/components/settings/StorageSettings.svelte';
  import SubscriptionSettings from '$lib/subscriptions/SubscriptionSettings.svelte';
  import RecommendationSettings from '$lib/recommendation/RecommendationSettings.svelte';
  import MetadataSettings from '$lib/components/MetadataSettings.svelte';
  import MetadataManager from '$lib/components/MetadataManager.svelte';
  import BackgroundTasks from '$lib/components/settings/BackgroundTasks.svelte';
  import EventsLog from '$lib/events/EventsLog.svelte';
  import ErrorLog from '$lib/components/settings/ErrorLog.svelte';
  import { settingsSections } from '$lib/components/settings/sections';
  import { detectAppVersion, getUiPlatform } from '$lib/platform';

  const platform = getUiPlatform();
  const section = $derived(settingsSections.find((entry) =>
    entry.id === page.params.section &&
    (!('desktop' in entry) || platform === 'desktop') &&
    (!('native' in entry) || isTauri())));

  let content: HTMLDivElement;
  let observer: MutationObserver | undefined;
  onDestroy(() => observer?.disconnect());
  afterNavigate(async ({ to }) => {
    observer?.disconnect();
    const hash = to?.url.hash.slice(1);
    if (!hash) return;
    await tick();
    if (!content || page.url.hash.slice(1) !== hash) return;
    const reveal = () => {
      const target = document.getElementById(hash);
      if (!target || !content.contains(target)) return;
      observer?.disconnect();
      const details = target.querySelector('details');
      if (details) details.open = true;
      target.scrollIntoView({ block: 'start' });
      if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
        target.animate([{ outline: '2px solid #34d399' }, { outline: '2px solid transparent' }], 1300);
      }
    };
    observer = new MutationObserver(reveal);
    observer.observe(content, { childList: true, subtree: true });
    reveal();
  });
</script>

<div class="page-content settings-page" bind:this={content}>
  <PageHeader title={section?.name ?? 'Settings'} back="Settings" />
  {#if section?.id === 'general'}
    <GeneralSettings />
  {:else if section?.id === 'about'}
    <SettingsSection target="version" title="Resonance Music Player">
      <dl class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-3 text-sm">
        <dt class="text-zinc-400">Version</dt>
        <dd class="select-text font-mono">{#await detectAppVersion()}?{:then version}{version}{:catch}Unavailable{/await}</dd>
        <dt class="text-zinc-400">Platform</dt>
        <dd class="capitalize">{#await isTauri() ? invoke<string>('app_platform') : 'Web'}?{:then os}{os}{:catch}Unavailable{/await}</dd>
        <dt class="text-zinc-400">License</dt><dd>GPL-3.0-or-later</dd>
      </dl>
      <p class="text-sm text-zinc-400">Include the version and platform when reporting an issue.</p>
    </SettingsSection>
    {#if platform === 'desktop' || updates.android}<AppUpdates about />{/if}
  {:else if section?.id === 'storage'}
    <StorageSettings />
  {:else if section?.id === 'subscriptions'}
    <SubscriptionSettings />
  {:else if section?.id === 'recommendation'}
    <RecommendationSettings />
  {:else if section?.id === 'metadata'}
    <MetadataSettings />
    <div id="manager"><MetadataManager /></div>
  {:else if section?.id === 'tasks'}
    <BackgroundTasks />
  {:else if section?.id === 'events'}
    <EventsLog />
  {:else if section?.id === 'errors'}
    <ErrorLog />
  {:else}
    <p class="text-sm text-zinc-400">This settings page is unavailable on this device.</p>
  {/if}
</div>

<style>
  .settings-page { max-width: 52rem; }
  .settings-page :global([id]) { scroll-margin-top: calc(var(--page-header-height, 0px) + 8px); }
</style>
