<script lang="ts">
  import '../app.css';
  import { tasks } from '$lib/stores/tasks.svelte';
  import { onMount, tick, untrack } from 'svelte';
  import { catalogueSync } from '$lib/catalogue-sync/sync.svelte';
  import { beforeNavigate, pushState } from '$app/navigation';
  import { page } from '$app/state';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { restoreApplicationData } from '$lib/services/app-startup';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import PlayerBar from '$lib/playback/PlayerBar.svelte';
  import QueueDrawer from '$lib/playback/QueueDrawer.svelte';
  import BottomNavigation from '$lib/components/BottomNavigation.svelte';
  import ContextMenu from '$lib/components/ContextMenu.svelte';
  import TagEditor from '$lib/components/TagEditor.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import ListeningStats from '$lib/events/ListeningStats.svelte';
  import { listeningStats } from '$lib/events/listening-stats.svelte';
  import TrackDetails from '$lib/recommendation/TrackDetails.svelte';
  import { trackDetails } from '$lib/recommendation/track-details.svelte';
  import { homeMixes } from '$lib/recommendation/home.svelte';
  import { homeDiscovery } from '$lib/recommendation/home-discovery.svelte';
  import { recommendationPreferences } from '$lib/recommendation/settings.svelte';
  import RemoveFromLibrary from '$lib/components/RemoveFromLibrary.svelte';
  import UpdateReview from '$lib/components/UpdateReview.svelte';
  import Toasts from '$lib/components/Toasts.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { online } from '$lib/stores/online.svelte';
  import { editor } from '$lib/stores/editor.svelte';
  import { desktop } from '$lib/stores/desktop.svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { lookupCatalogue } from '$lib/services/catalogue-query';
  import { removeOfflineCandidates, replaceCatalogueTrack } from '$lib/services/catalogue';
  import { onBackButtonPress } from '@tauri-apps/api/app';
  import { player } from '$lib/playback/player.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { clearTrackSelectionOutside } from '$lib/stores/track-selection.svelte';
  import { connectPlaybackSession } from '$lib/playback/playback-lifecycle.svelte';
  import { connectPlaybackPreparation } from '$lib/playback/playback-preparation.svelte';
  import { connectAndroidMedia, getAndroidMediaBridge } from '$lib/playback/android-media.svelte';
  import { trackIdentity } from '$lib/services/tracks';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { setUiPlatform } from '$lib/platform';
  import { dismissTopOverlay } from '$lib/services/overlay-back';
  import { connectErrorLog, recordError } from '$lib/services/error-log';

  import { connectNavigationMemory } from '$lib/services/navigation-memory';
  beforeNavigate((navigation) => {
    if (navigation.type === 'popstate' && (navigation.delta ?? 0) < 0 && dismissTopOverlay())
      navigation.cancel();
  });
  connectNavigationMemory();
  let { children, data } = $props();
  const platform = untrack(() => data.platform);
  setUiPlatform(platform);
  const mobile = platform === 'mobile';
  let viewportWidth = $state(0);
  let preferencesReady = $state(false);
  const playerExpanded = $derived(page.state.playerExpanded === true);
  const dockedQueue = $derived(platform === 'desktop' && viewportWidth >= 1280 && !desktop.mini && !playerExpanded);
  const queueOverlay = $derived(queue.isDrawerOpen && !dockedQueue && !desktop.mini);
  $effect(() => {
    if (dockedQueue && queue.isDrawerOpen) queue.isDrawerOpen = false;
  });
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
  const cacheEnabled = $derived(preferences.value.cacheEnabled);
  const cacheLimit = $derived(preferences.value.cacheLimit);
  const cacheGB = $derived(preferences.value.cacheGB);
  const automaticDownload = $derived(preferences.value.automaticDownload);
  $effect(() => {
    if (preferencesReady && isTauri())
      void preferences.syncCache({ cacheEnabled, cacheLimit, cacheGB }).catch((error) =>
        toasts.show(error),
      );
  });
  $effect(() => {
    const behavior = preferences.value.closeBehavior;
    if (preferencesReady && isTauri() && !mobile)
      void invoke('set_close_behavior', { behavior }).catch((error) => toasts.show(error));
  });
  $effect(() => {
    const scope = automaticDownload;
    if (preferencesReady && library.ready && isTauri())
      void untrack(() => downloads.configureAutomatic(scope)).catch((error) => toasts.show(error));
  });
  $effect(() => {
    const failure = player.failure;
    if (!player.error) return;
    if (!failure) {
      toasts.show(player.error);
      return;
    }
    // Queue loads report their own failure for the requested occurrence. A later
    // catalogue refresh must not reissue a dismissed playback notification.
    untrack(() => {
      const current = queue.currentTrack;
      if (!queue.loadingTrack && current && player.failureTrackIdentity === trackIdentity(current))
        queue.reportFailure(current, failure);
    });
  });
  $effect(() => {
    if (desktop.error) toasts.show(desktop.error);
  });
  $effect(() => {
    if (online.error) toasts.show(online.error);
  });
  onMount(() => {
    const androidBridge = getAndroidMediaBridge();
    const androidBack = androidBridge && onBackButtonPress(({ canGoBack }) => {
      if (dismissTopOverlay()) return;
      if (canGoBack) history.back();
      else androidBridge.postMessage('background');
    });
    void androidBack?.catch((error) => recordError('Android navigation', error));
    const releaseErrors = connectErrorLog();
    const metadataListener = isTauri() && !mobile ? listen<string>('metadata-track-updated', ({ payload }) => {
      if (!payload) return;
      void lookupCatalogue([payload]).then((tracks) => tracks.forEach(replaceCatalogueTrack))
        .catch((error) => recordError('Metadata catalogue refresh', error));
    }) : undefined;
    void metadataListener?.catch((error) => recordError('Metadata catalogue refresh', error));
    let releaseCatalogueSync: (() => void) | undefined;
    const releaseConnectivity = connectivity.connect();
    let releaseHomeDiscovery: (() => void) | undefined;
    const releaseDownloadsConnectivity = downloads.connectConnectivity();
    const releaseMembership = library.subscribeMembership((tracks) => {
      void downloads.updateAutomaticMembership(tracks).catch((error) => toasts.show(error));
      removeOfflineCandidates(tracks);
    });
    const releaseHome = recommendationPreferences.connect((settings) => {
      if (!settings.offlineEnabled) homeMixes.cancel();
    });
    const releaseTasks = isTauri() ? tasks.connect() : undefined;
    const releasePlayback = connectPlaybackSession();
    const releaseRadio = queue.radio.connect();
    const releasePreparation = connectPlaybackPreparation();
    const releaseAndroidMedia = connectAndroidMedia();
    preferences.restore();
    preferencesReady = true;

    let disposed = false;
    let wakeTimer: ReturnType<typeof setTimeout> | undefined;
    let frame = 0;
    const afterPaint = new Promise<void>((resolve) => {
      // Hidden windows may not receive animation frames.
      wakeTimer = setTimeout(resolve, 1200);
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(() => resolve());
      });
    });
    void Promise.all([restoreApplicationData(), afterPaint]).then(([migrated]) => {
      if (disposed) return;
      releaseCatalogueSync = catalogueSync.connect(migrated);
      clearTimeout(wakeTimer);
      cancelAnimationFrame(frame);
      wakeTimer = setTimeout(() => {
        if (!disposed && isTauri()) releaseHomeDiscovery = homeDiscovery.connect();
      }, mobile ? 1200 : 400);
    }).catch((error) => recordError('Application startup', error));

    let release = () => {};
    if (!mobile) {
      void desktop
        .connect()
        .then((stop) => {
          if (disposed) stop();
          else release = stop;
        })
        .catch((e) => {
          desktop.error = String(e);
        });
    }
    return () => {
      clearTimeout(wakeTimer);
      cancelAnimationFrame(frame);
      releaseTasks?.();
      void androidBack?.then((listener) => listener.unregister(), () => {}).catch((error) =>
        recordError('Android navigation', error));
      releaseErrors();
      void metadataListener?.then((unlisten) => unlisten(), () => {});
      releaseCatalogueSync?.();
      releasePlayback();
      releaseRadio();
      releasePreparation();
      releaseAndroidMedia();
      releaseConnectivity();
      releaseHomeDiscovery?.();
      releaseDownloadsConnectivity();
      releaseMembership();
      releaseHome();
      disposed = true;
      release();
    };
  });
  $effect(() => {
    const track = queue.currentTrack && library.snapshot(queue.currentTrack);
    if (track && isTauri() && !mobile)
      void invoke('notify_track', {
        title: preferences.displayTitle(track),
        artist: track.artist?.trim() || 'Unknown Artist',
      }).catch((e) => {
        desktop.error = String(e);
      });
  });
</script>

<!-- Global Event Listener: Matikan klik kanan bawaan browser dan tutup custom menu saat klik sembarang tempat -->
<svelte:window
  bind:innerWidth={viewportWidth}
  onpointerdowncapture={clearTrackSelectionOutside}
  onclickcapture={(event) => {
    if (event.detail === 0) clearTrackSelectionOutside(event);
  }}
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
  style:--chrome-top={mobile ? 'env(safe-area-inset-top, 0px)' : '44px'}
  style:padding-top={mobile ? 'var(--chrome-top)' : undefined}
  style:padding-left={mobile ? 'env(safe-area-inset-left)' : undefined}
  style:padding-right={mobile ? 'env(safe-area-inset-right)' : undefined}
>
  {#if !mobile}
    <div inert={playerExpanded && !editor.track && !library.pendingRemoval}><TitleBar /></div>
  {/if}
  {#if !desktop.mini}<div
      inert={playerExpanded || queueOverlay}
      class="relative flex min-h-0 min-w-0 flex-1 overflow-hidden"
    >
      {#if !mobile}<Sidebar />{/if}

      <main
        class="min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-none bg-zinc-950 px-4 pb-4 [scrollbar-gutter:stable] sm:px-6 sm:pb-6 lg:px-8 lg:pb-8"
        onscrollcapture={() => contextMenu.closeIfAnchorMoved()}
      >
        {@render children()}
      </main>
      {#if dockedQueue}<QueueDrawer docked />{/if}
    </div>{:else}<div class="flex-1"></div>{/if}

  <div class="contents" inert={queueOverlay}>
    <PlayerBar expanded={playerExpanded} queueDocked={dockedQueue} onopen={openPlayer} onclose={closePlayer} />
  </div>

  {#if queueOverlay}<QueueDrawer />{/if}

  {#if !desktop.mini && !playerExpanded}
    <div class="contents" inert={queueOverlay}><BottomNavigation /></div>
  {/if}

  <UpdateReview />
  <Toasts />
  {#if library.pendingRemoval}{#key library.pendingRemoval.id}<RemoveFromLibrary />{/key}{/if}
  {#if listeningStats.track}
    <Modal title="Listening statistics" width="2xl" onclose={() => (listeningStats.track = null)}>
      <p class="mb-4 truncate font-medium text-zinc-100">{listeningStats.track.title}</p>
      <ListeningStats youtubeId={listeningStats.track.youtubeId} />
    </Modal>
  {/if}
  {#if trackDetails.track}
    {#key trackDetails.track.id}
      <TrackDetails track={trackDetails.track} onclose={() => (trackDetails.track = null)} />
    {/key}
  {/if}
  {#if editor.track}{#key editor.track.id}<TagEditor />{/key}{/if}
  <ContextMenu />
</div>
