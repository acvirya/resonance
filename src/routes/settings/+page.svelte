<script lang="ts">
  import { ChevronRight } from 'lucide-svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { settingsSections } from '$lib/components/settings/sections';
  import { getUiPlatform } from '$lib/platform';
  import PageHeader from '$lib/components/PageHeader.svelte';
  const platform = getUiPlatform();
  const sections = settingsSections.filter((section) =>
    (!('desktop' in section) || platform === 'desktop') && (!('native' in section) || isTauri()));
</script>

<div class="page-content">
  <PageHeader title="Settings" />
  <nav
    aria-label="Settings categories"
    class="overflow-hidden rounded-2xl border border-zinc-800 bg-zinc-900/30"
  >
    {#each sections as link (link.id)}
      <a
        href={`/settings/${link.id}`}
        class="group flex min-h-20 items-center gap-4 border-b border-zinc-800/70 px-5 text-sm font-medium transition-colors last:border-0 hover:bg-zinc-800/60"
      >
        <span
          class="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-zinc-800/70 text-emerald-300"
          ><link.icon class="h-5 w-5" /></span
        >
        <span class="flex-1">{link.name}</span>
        <ChevronRight class="h-4 w-4 text-zinc-500 group-hover:text-zinc-200" />
      </a>
    {/each}
  </nav>
</div>
