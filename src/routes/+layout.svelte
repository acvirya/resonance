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
  import BottomNavigation from '$lib/components/BottomNavigation.svelte';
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
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { connectPlaybackSession } from '$lib/services/playback-lifecycle.svelte';
  import { connectPlaybackPreparation } from '$lib/services/playback-preparation.svelte';
  import { trackIdentity } from '$lib/services/tracks';
  import { downloads } from '$lib/stores/downloads.svelte';
  import { undo } from '$lib/stores/undo.svelte';

  import { connectNavigationMemory } from '$lib/services/navigation-memory';
  connectNavigationMemory();
  let { children } = $props();
  let startupError = $state('');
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
    if (
      player.error &&
      player.failure &&
      queue.currentTrack &&
      player.failureTrackIdentity === trackIdentity(queue.currentTrack)
    )
      queue.reportFailure(queue.currentTrack, player.failure);
    else if (player.error && !player.failure) toasts.show(player.error);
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
    const releaseConnectivity = connectivity.connect();
    const releaseDownloadsConnectivity = downloads.connectConnectivity();
    const releasePlayback = connectPlaybackSession();
    const releasePreparation = connectPlaybackPreparation();
    preferences.restore();
    library.restore();
    playlists.restore();
    void downloads
      .initialize()
      .catch((error) => toasts.show(`Antrean download gagal dipulihkan: ${String(error)}`));
    void (async () => {
      try {
        if (isTauri()) await initializeLibrary();
        else library.ready = true;
        await undo.refresh();
      } catch (error) {
        startupError = `Migrasi collections belum selesai: ${String(error)}`;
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
      releasePreparation();
      releaseConnectivity();
      releaseDownloadsConnectivity();
      disposed = true;
      release();
    };
  });
  $effect(() => {
    const track = queue.currentTrack;
    if (track && isTauri())
      void invoke('notify_track', {
        title: track.title,
        artist: track.artist?.trim() || 'Unknown Artist',
      }).catch((e) => {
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
  }}
/>

<div
  class="flex h-dvh w-full min-w-0 flex-col overflow-hidden bg-zinc-950 font-sans text-zinc-100 antialiased selection:bg-emerald-500/30"
>
  <div inert={playerExpanded}><TitleBar /></div>
  {#if !desktop.mini}<div
      inert={playerExpanded || queue.isDrawerOpen}
      class="relative flex min-h-0 min-w-0 flex-1 overflow-hidden"
    >
      <Sidebar />

      <main
        class="min-h-0 min-w-0 flex-1 overflow-y-auto bg-zinc-950 p-4 sm:p-6 lg:p-8"
        onscrollcapture={() => contextMenu.closeIfAnchorMoved()}
      >
        {@render children()}
      </main>
    </div>{:else}<div class="flex-1"></div>{/if}

  <div class="contents" inert={queue.isDrawerOpen}>
    <PlayerBar expanded={playerExpanded} onopen={openPlayer} onclose={closePlayer} />
  </div>

  {#if queue.isDrawerOpen && !desktop.mini}<QueueDrawer />{/if}

  {#if !desktop.mini && !playerExpanded}
    <div class="contents" inert={queue.isDrawerOpen}><BottomNavigation /></div>
  {/if}

  <!-- Mount Custom Context Menu -->
  <ContextMenu />
  <Toasts />
  {#if library.pendingRemoval}{#key library.pendingRemoval.id}<RemoveFromLibrary />{/key}{/if}
  {#if editor.track}{#key editor.track.id}<TagEditor />{/key}{/if}
</div>
