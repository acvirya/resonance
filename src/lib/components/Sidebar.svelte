<script lang="ts">
  import PlaylistCover from './PlaylistCover.svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  import { page } from '$app/state';
  import { primaryNavigation, isNavigationActive } from '$lib/navigation';
</script>

<aside
  aria-label="Navigation"
  class="hidden h-full min-h-0 w-16 shrink-0 flex-col overflow-y-auto overscroll-none border-r border-zinc-800 bg-zinc-950 px-2 py-4 md:flex lg:w-52 lg:px-3"
>
  <nav aria-label="Main navigation" class="shrink-0 space-y-1">
    {#each primaryNavigation as link}
      {@const active = isNavigationActive(page.url.pathname, link.href)}
      <a
        href={link.href}
        aria-label={link.name}
        aria-current={active ? 'page' : undefined}
        title={link.name}
        class="flex min-h-12 items-center justify-center gap-3 rounded-lg px-3 lg:justify-start text-sm font-medium transition-colors {active
          ? 'bg-emerald-400/10 text-emerald-300'
          : 'text-zinc-400 hover:bg-zinc-900 hover:text-white'}"
      >
        <link.icon class="h-5 w-5 shrink-0" /><span class="hidden lg:inline">{link.name}</span>
      </a>
    {/each}
  </nav>
  <div class="mt-6 hidden min-h-0 flex-1 overflow-y-auto border-t border-zinc-800 pt-5 lg:block">
    <a
      href="/playlists"
      class="mb-2 flex min-h-11 items-center px-3 text-[11px] font-semibold tracking-widest text-zinc-500 uppercase"
      >Pinned Playlists</a
    >
    {#each playlists.items.filter((p) => p.pinned) as playlist (playlist.id)}
      <a
        href={`/playlists/${encodeURIComponent(playlist.id)}`}
        class="flex items-center gap-3 rounded-lg px-3 py-2 text-sm text-zinc-400 hover:bg-zinc-900 hover:text-white"
        ><PlaylistCover {playlist} size={28} /><span class="truncate">{playlist.name}</span></a
      >
    {:else}<p class="px-3 text-xs leading-relaxed text-zinc-400">
        Pin a playlist for quick access.
      </p>{/each}
  </div>
</aside>
