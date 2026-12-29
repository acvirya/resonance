<script lang="ts">
  import { ChevronRight, Search, X } from 'lucide-svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { settingsSections, searchSettings } from '$lib/components/settings/sections';
  import { getUiPlatform } from '$lib/platform';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import { recommendationPreferences } from '$lib/recommendation/settings.svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import { onMount } from 'svelte';

  const platform = getUiPlatform();
  const sections = settingsSections.filter((section) =>
    (!('desktop' in section) || platform === 'desktop') && (!('native' in section) || isTauri()));
  const groups = [...new Set(sections.map(section => section.group))];
  let query = $state('');
  $effect(() => { query = page.url.searchParams.get('q') ?? ''; });
  const results = $derived(searchSettings(query, sections, {
    native: isTauri(), desktop: platform === 'desktop', extractor: recommendationPreferences.desktopExtractor,
  }));
  onMount(() => { void recommendationPreferences.load().catch(() => {}); });

  function search(value: string) {
    query = value;
    const url = new URL(page.url);
    if (value) url.searchParams.set('q', value);
    else url.searchParams.delete('q');
    void goto(url, { keepFocus: true, noScroll: true, replaceState: true });
  }
</script>

<div class="page-content settings-index">
  <PageHeader title="Settings">
    <div class="flex items-center gap-3 rounded-xl border border-zinc-800 bg-zinc-900/70 px-4 focus-within:border-emerald-400">
      <Search class="size-4 shrink-0 text-zinc-400" aria-hidden="true" />
      <input class="h-12 min-w-0 flex-1 bg-transparent text-sm outline-none" type="search"
        aria-label="Search settings" placeholder="Search settings" value={query}
        oninput={event => search(event.currentTarget.value)} />
      {#if query}
        <button class="icon-button size-8" aria-label="Clear search" onclick={() => search('')}><X class="size-4" /></button>
      {/if}
    </div>
  </PageHeader>
  {#if query.trim()}
    <nav aria-label="Search results" class="divide-y divide-zinc-800">
      {#each results as result}
        <a href={`/settings/${result.category.id}#${result.target}`} class="row">
          <result.category.icon class="size-5 shrink-0 text-emerald-300" />
          <span class="grow">{result.label}<small>{result.category.name}</small></span>
          <ChevronRight class="size-4 shrink-0 text-zinc-500" />
        </a>
      {:else}
        <p role="status" class="py-6 text-sm text-zinc-400">No matching settings. Try another keyword.</p>
      {/each}
    </nav>
  {:else}
    <nav aria-label="Settings categories" class="groups">
      {#each groups as group}
        <section>
          <h3 class="mb-2 text-xs font-semibold tracking-wide text-zinc-400">{group}</h3>
          <div class="divide-y divide-zinc-800/70 rounded-xl border border-zinc-800 bg-zinc-900/35">
            {#each sections.filter(item => item.group === group) as link (link.id)}
              <a href={`/settings/${link.id}`} class="row" aria-label={link.name}>
                <link.icon class="size-5 shrink-0 text-emerald-300" />
                <span class="grow">{link.name}<small>{link.description}</small></span>
                <ChevronRight class="size-4 shrink-0 text-zinc-500" />
              </a>
            {/each}
          </div>
        </section>
      {/each}
    </nav>
  {/if}
</div>

<style>
  .settings-index { container-type: inline-size; max-width: 64rem; }
  .groups { display: grid; gap: 1.25rem; }
  @container (min-width: 740px) {
    .groups { grid-template-columns: 1fr 1fr; }
  }
  .row { display: flex; align-items: center; gap: 0.875rem; padding: 0.875rem 1rem; font-size: .9rem; font-weight: 500; }
  .row:hover, .row:focus-visible { background: #27272a80; }
  small { display: block; font-size: .78rem; color: #a1a1aa; margin-top: .15rem; font-weight: 400; }
  input::-webkit-search-cancel-button { display: none; }
</style>
