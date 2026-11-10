<script lang="ts">
  import { Star, Music, Heart, Bookmark, History, Disc3, Settings, Plus } from 'lucide-svelte';
  import { page } from '$app/state';

  // Deteksi route aktif secara reaktif
  let currentPath = $derived(page.url.pathname);

  function isActive(path: string): boolean {
    if (path === '/') return currentPath === '/';
    return currentPath.startsWith(path);
  }
</script>

<aside
  class="flex h-full w-64 flex-col border-r border-zinc-800 bg-zinc-950/80 p-4 backdrop-blur-md select-none"
>
  <!-- Brand / Logo -->
  <div class="mt-4 mb-8 flex items-center gap-3 px-2">
    <div
      class="flex h-9 w-9 items-center justify-center rounded-xl bg-linear-to-br from-emerald-400 to-cyan-500 shadow-lg shadow-emerald-500/20"
    >
      <Disc3 class="animate-spin-slow h-5 w-5 text-zinc-950" />
    </div>
    <div>
      <h1 class="text-base font-bold tracking-tight text-white">Resonance</h1>
      <p class="text-xs text-zinc-400">Personal Music Manager</p>
    </div>
  </div>

  <!-- Navigation Menu -->
  <nav class="space-y-1">
    <a
      href="/explore"
      class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors {isActive(
        '/explore',
      )
        ? 'bg-zinc-800/80 text-white shadow-sm'
        : 'text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-200'}"
    >
      <Star class="h-4 w-4 {isActive('/explore') ? 'text-emerald-400' : ''}" />
      <span>Explore</span>
    </a>

    <a
      href="/"
      class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors {isActive(
        '/',
      )
        ? 'bg-zinc-800/80 text-white shadow-sm'
        : 'text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-200'}"
    >
      <Music class="h-4 w-4 {isActive('/') ? 'text-emerald-400' : ''}" />
      <span>Library</span>
    </a>

    <a
      href="/favorites"
      class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors {isActive(
        '/favorites',
      )
        ? 'bg-zinc-800/80 text-white shadow-sm'
        : 'text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-200'}"
    >
      <Heart class="h-4 w-4 {isActive('/favorites') ? 'text-emerald-400' : ''}" />
      <span>Favorites</span>
    </a>

    <a
      href="/playlists"
      class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors {isActive(
        '/playlists',
      )
        ? 'bg-zinc-800/80 text-white shadow-sm'
        : 'text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-200'}"
    >
      <Bookmark class="h-4 w-4 {isActive('/playlists') ? 'text-emerald-400' : ''}" />
      <span>Playlists</span>
    </a>

    <a
      href="/recent"
      class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors {isActive(
        '/recent',
      )
        ? 'bg-zinc-800/80 text-white shadow-sm'
        : 'text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-200'}"
    >
      <History class="h-4 w-4 {isActive('/recent') ? 'text-emerald-400' : ''}" />
      <span>Recent</span>
    </a>
  </nav>

  <!-- Divider -->
  <hr class="my-6 border-zinc-800/60" />

  <!-- Playlists Section -->
  <div class="flex-1 overflow-y-auto">
    <div class="mb-2 flex items-center justify-between px-3">
      <span class="text-xs font-semibold tracking-wider text-zinc-400 uppercase"
        >Pinned Playlists</span
      >
      <button
        class="rounded-md p-1 text-zinc-400 transition-colors hover:bg-zinc-800 hover:text-white"
        title="New Playlist"
      >
        <Plus class="h-3.5 w-3.5" />
      </button>
    </div>
    <ul class="space-y-1 text-sm text-zinc-400">
      <li>
        <button
          class="w-full cursor-pointer rounded-md px-3 py-1.5 text-left transition-colors hover:bg-zinc-900/60 hover:text-zinc-200"
        >
          Chill Vibes
        </button>
      </li>
      <li>
        <button
          class="w-full cursor-pointer rounded-md px-3 py-1.5 text-left transition-colors hover:bg-zinc-900/60 hover:text-zinc-200"
        >
          Coding Focus
        </button>
      </li>
    </ul>
  </div>

  <!-- Bottom Settings -->
  <div class="border-t border-zinc-800/60 pt-4">
    <a
      href="/settings"
      class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors {isActive(
        '/settings',
      )
        ? 'bg-zinc-800/80 text-white shadow-sm'
        : 'text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-200'}"
    >
      <Settings class="h-4 w-4 {isActive('/settings') ? 'text-emerald-400' : ''}" />
      <span>Settings</span>
    </a>
  </div>
</aside>
