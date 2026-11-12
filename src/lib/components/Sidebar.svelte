<script lang="ts">
  import { Star, Music, Heart, Bookmark, History, Disc3, Settings } from 'lucide-svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  import { page } from '$app/state';
  let { mobile = false, onclose = () => {} }: { mobile?: boolean; onclose?: () => void } = $props();
  const links = [
    { href: '/explore', name: 'Explore', icon: Star },
    { href: '/', name: 'Library', icon: Music },
    { href: '/favorites', name: 'Favorites', icon: Heart },
    { href: '/playlists', name: 'Playlists', icon: Bookmark },
    { href: '/recent', name: 'Recent', icon: History },
    { href: '/settings', name: 'Settings', icon: Settings },
  ];
</script>

<aside
  aria-label="Navigation"
  class="flex h-full min-h-0 shrink-0 flex-col border-r border-zinc-800 bg-zinc-950 p-3 {mobile
    ? 'w-full overflow-y-auto border-0'
    : 'hidden w-20 md:flex lg:w-60'}"
>
  <div class="mb-6 flex h-12 shrink-0 items-center gap-3 px-2">
    <div
      class="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-linear-to-br from-emerald-400 to-cyan-400 text-zinc-950"
    >
      <Disc3 class="h-6 w-6" />
    </div>
    <div class={mobile ? 'min-w-0 flex-1' : 'hidden min-w-0 lg:block'}>
      <h1 class="text-base font-bold tracking-tight">Resonance</h1>
      <p class="text-[11px] text-zinc-500">Your music, everywhere.</p>
    </div>
  </div>
  <nav aria-label="Main navigation" class="shrink-0 space-y-1">
    {#each links as link}
      {@const active =
        page.url.pathname === link.href ||
        (link.href === '/playlists' && page.url.pathname.startsWith('/playlists/'))}
      <a
        data-drawer-focus={mobile && link.name === 'Explore' ? true : undefined}
        href={link.href}
        aria-label={link.name}
        aria-current={active ? 'page' : undefined}
        title={link.name}
        onclick={onclose}
        class="flex min-h-12 items-center gap-3 rounded-xl px-4 text-sm font-medium transition-colors {active
          ? 'bg-emerald-400/10 text-emerald-300'
          : 'text-zinc-400 hover:bg-zinc-900 hover:text-white'}"
      >
        <link.icon class="h-5 w-5 shrink-0" /><span class={mobile ? '' : 'hidden lg:inline'}
          >{link.name}</span
        >
      </a>
    {/each}
  </nav>
  <div
    class="mt-6 min-h-0 flex-1 overflow-y-auto border-t border-zinc-800 pt-5 {mobile
      ? 'min-h-24 shrink-0'
      : 'hidden lg:block'}"
  >
    <a
      href="/playlists"
      onclick={onclose}
      class="mb-2 flex min-h-11 items-center px-4 text-[11px] font-semibold tracking-widest text-zinc-500 uppercase"
      >Pinned Playlists</a
    >
    {#each playlists.items.filter((p) => p.pinned) as playlist (playlist.id)}
      <a
        href={`/playlists/${encodeURIComponent(playlist.id)}`}
        onclick={onclose}
        class="block truncate rounded-lg px-4 py-3 text-sm text-zinc-400 hover:bg-zinc-900 hover:text-white"
        >{playlist.name}</a
      >
    {:else}<p class="px-4 text-xs leading-relaxed text-zinc-600">
        Pin playlist favorit agar mudah diakses.
      </p>{/each}
  </div>
</aside>
