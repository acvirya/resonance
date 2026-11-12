<script lang="ts">
  import '../app.css';
  import { onMount, tick } from 'svelte';
  import { pushState } from '$app/navigation';
  import { page } from '$app/state';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  import { initializeLibrary } from '$lib/services/library';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import PlayerBar from '$lib/components/PlayerBar.svelte';
  import QueueDrawer from '$lib/components/QueueDrawer.svelte';
  import Drawer from '$lib/components/Drawer.svelte';
  import ContextMenu from '$lib/components/ContextMenu.svelte';
  import TagEditor from '$lib/components/TagEditor.svelte';
  import RemoveFromLibrary from '$lib/components/RemoveFromLibrary.svelte';
  import Toasts from '$lib/components/Toasts.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { online } from '$lib/stores/online.svelte';
  import { editor } from '$lib/stores/editor.svelte';
  import { desktop } from '$lib/stores/desktop.svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { player } from '$lib/stores/player.svelte';
  import { queue } from '$lib/stores/queue.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { Menu } from 'lucide-svelte';
  import { connectPlaybackSession } from '$lib/services/playback-lifecycle.svelte';

  let { children } = $props();
  let startupError = $state('');
  let navigationOpen = $state(false);
  const playerExpanded = $derived(page.state.playerExpanded === true);
  let closingPlayer: Promise<void> | null = null;
  function openPlayer() {
    if (!playerExpanded) pushState('', { ...page.state, playerExpanded: true });
  }
  function closePlayer(): Promise<void> {
    if (closingPlayer) return closingPlayer;
    if (!playerExpanded) return Promise.resolve();
    closingPlayer = new Promise<void>((resolve) => {
      window.addEventListener(
        'popstate',
        () => {
          void tick().then(() => {
            closingPlayer = null;
            resolve();
          });
        },
        { once: true },
      );
      history.back();
    });
    return closingPlayer;
  }
  $effect(() => {
    if (isTauri()) void preferences.syncCache().catch((error) => toasts.show(error));
  });
  $effect(() => {
    const behavior = preferences.value.closeBehavior;
    if (isTauri())
      void invoke('set_close_behavior', { behavior }).catch((error) => toasts.show(error));
  });
  $effect(() => {
    if (player.error) toasts.show(player.error);
  });
  $effect(() => {
    if (desktop.error) toasts.show(desktop.error);
  });
  $effect(() => {
    if (online.error) toasts.show(online.error);
  });
  $effect(() => {
    if (startupError) toasts.show(startupError);
  });
  onMount(() => {
    const releasePlayback = connectPlaybackSession();
    preferences.restore();
    library.restore();
    playlists.restore();
    void (async () => {
      try {
        if (isTauri()) await initializeLibrary();
        else library.ready = true;
      } catch (error) {
        startupError = `Migrasi library belum selesai: ${String(error)}`;
      }
    })();
    let disposed = false;
    let release = () => {};
    void desktop
      .connect()
      .then((stop) => {
        if (disposed) stop();
        else release = stop;
      })
      .catch((e) => {
        desktop.error = String(e);
      });
    return () => {
      releasePlayback();
      disposed = true;
      release();
    };
  });
  $effect(() => {
    const track = queue.currentTrack;
    if (track && isTauri())
      void invoke('notify_track', { title: track.title, artist: track.artist ?? '' }).catch((e) => {
        desktop.error = String(e);
      });
  });
</script>

<!-- Global Event Listener: Matikan klik kanan bawaan browser dan tutup custom menu saat klik sembarang tempat -->
<svelte:window
  oncontextmenu={(e) => {
    // Matikan menu default browser dan tutup context menu jika klik di area tidak valid
    e.preventDefault();
    contextMenu.close();
  }}
  onclick={() => contextMenu.close()}
  onkeydown={(e) => {
    if (e.key === 'Escape') contextMenu.close();
  }}
  onresize={() => {
    contextMenu.close();
    if (window.innerWidth >= 768) navigationOpen = false;
  }}
/>

<div
  class="flex h-dvh w-full min-w-0 flex-col overflow-hidden bg-zinc-950 font-sans text-zinc-100 antialiased selection:bg-emerald-500/30"
>
  <div inert={playerExpanded}><TitleBar /></div>
  {#if !desktop.mini}<div
      inert={playerExpanded || queue.isDrawerOpen || navigationOpen}
      class="relative flex min-h-0 min-w-0 flex-1 overflow-hidden"
    >
      <Sidebar />

      <main
        class="min-h-0 min-w-0 flex-1 overflow-y-auto bg-zinc-950 p-4 sm:p-6 lg:p-8"
        onscrollcapture={() => contextMenu.closeIfAnchorMoved()}
      >
        <button
          class="button-secondary sticky top-0 z-20 mb-4 bg-zinc-950 md:hidden"
          aria-label="Open navigation"
          aria-expanded={navigationOpen}
          onclick={() => (navigationOpen = true)}><Menu class="h-4 w-4" />Menu</button
        >
        {@render children()}
      </main>
    </div>{:else}<div class="flex-1"></div>{/if}

  <div class="contents" inert={queue.isDrawerOpen || navigationOpen}>
    <PlayerBar expanded={playerExpanded} onopen={openPlayer} onclose={closePlayer} />
  </div>

  {#if queue.isDrawerOpen && !desktop.mini}<QueueDrawer />{/if}

  {#if navigationOpen && !desktop.mini}
    <Drawer label="Navigation" onclose={() => (navigationOpen = false)}>
      <Sidebar mobile onclose={() => (navigationOpen = false)} />
    </Drawer>
  {/if}

  <!-- Mount Custom Context Menu -->
  <ContextMenu />
  <Toasts />
  {#if library.pendingRemoval}{#key library.pendingRemoval.id}<RemoveFromLibrary />{/key}{/if}
  {#if editor.track}{#key editor.track.id}<TagEditor />{/key}{/if}
</div>
