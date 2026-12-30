<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { Compass } from 'lucide-svelte';
  import { onMount } from 'svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import PlaylistCover from '$lib/components/PlaylistCover.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import SubscriptionNews from '$lib/subscriptions/SubscriptionNews.svelte';
  import HomeTracks from '$lib/recommendation/HomeTracks.svelte';
  import HomeMixes from '$lib/recommendation/HomeMixes.svelte';
  import { homeDiscovery } from '$lib/recommendation/home-discovery.svelte';
  import { home, homeMixKey, homeMixes, listeningTime, pickHomeTracks, rediscoverReason, visibleHomeMixes } from '$lib/recommendation/home.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { connectivity } from '$lib/stores/connectivity.svelte';
  import { playlists } from '$lib/stores/playlists.svelte';

  let timestamp = $state(Date.now());
  let loaded = $state(false);
  let subscribed = $state(false);
  const day = $derived(new Date(timestamp).toDateString());
  const mixKey = $derived(homeMixKey(day));
  const pinned = $derived(playlists.items.filter((playlist) => playlist.pinned).slice(0, 6));
  const shelves = $derived.by(() => {
    const seen = new Set<string>();
    const current = queue.currentTrack;
    if (current) seen.add(current.youtubeId ?? current.id);
    const recent = pickHomeTracks([...library.recentTracks.slice(0, 12), ...(home.catalogue?.recent ?? [])]
      .map((track) => ({ track })), seen);
    const onRepeat = pickHomeTracks((home.listening?.onRepeat ?? []).map((track) => ({ track })), seen);
    const rediscover = pickHomeTracks((home.listening?.rediscover ?? []).flatMap(({ track, lastPlayedAt }) => {
      const current = library.snapshot(track);
      return current.inLibrary ? [{ track: current, reason: rediscoverReason(lastPlayedAt, timestamp) }] : [];
    }), seen);
    const cached = homeMixes.result;
    const mixes = cached && cached.key === mixKey ? visibleHomeMixes(cached.mixes, seen) : [];
    for (const mix of mixes) for (const track of mix.tracks) seen.add(track.youtubeId ?? track.id);
    const added = onRepeat.length && rediscover.length ? [] : pickHomeTracks(
      (home.catalogue?.recentlyAdded ?? []).map((track) => ({ track: library.snapshot(track) })).filter(({ track }) => track.inLibrary),
      seen,
    );
    return { recent, onRepeat, rediscover, added, mixes };
  });
  const week = $derived(home.listening?.week);
  const discovery = $derived(homeDiscovery.tracks
    .map((track) => ({ track: library.snapshot(track) }))
    .filter(({ track }) => !track.inLibrary));

  function refresh() {
    timestamp = Date.now();
    if (!isTauri()) {
      loaded = true;
      return;
    }
    void home.refreshCatalogue().finally(() => { loaded = true; });
    void home.refreshListening().then(() => {
      if (home.listening?.week.current.listenedMs) {
        void home.refreshTaste();
        void homeDiscovery.refreshEmptyHistory();
      }
    });
  }

  onMount(() => {
    refresh();
    const timer = setInterval(refresh, 60_000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (library.ready && isTauri()) {
      const revision = library.revision;
      const timer = setTimeout(() => { if (revision === library.revision) refresh(); }, 150);
      return () => clearTimeout(timer);
    }
  });
</script>

<div class="page-content">
  <PageHeader title="Home" />
  <div class="space-y-8 pb-4">
    <HomeMixes key={mixKey} {timestamp} mixes={shelves.mixes} />
    {#if pinned.length}
      <ul aria-label="Pinned playlists" class="grid grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))] gap-2 lg:hidden">
        {#each pinned as playlist (playlist.id)}
          <li class="min-w-0">
            <a href={`/playlists/${encodeURIComponent(playlist.id)}`} class="flex items-center gap-3 rounded-lg border border-zinc-800 p-2.5 hover:bg-zinc-900">
              <PlaylistCover {playlist} size={40} />
              <span class="truncate text-sm font-medium">{playlist.name}</span>
            </a>
          </li>
        {/each}
      </ul>
    {/if}
    <HomeTracks title="Jump back in" items={shelves.recent} />
    <HomeTracks artwork title="On Repeat" items={shelves.onRepeat} />
    <SubscriptionNews bind:subscribed />
    {#if discovery.length || homeDiscovery.hasMore || homeDiscovery.pending || homeDiscovery.error}
      <HomeTracks artwork title="You Might Like These" items={discovery}>
        {#snippet footer()}
          {#if homeDiscovery.pending}
            <p role="status" class="text-sm text-zinc-400">Finding tracks on YouTube Music…</p>
          {:else if homeDiscovery.error}
            <p role="status" class="text-sm text-zinc-400">
              {homeDiscovery.error === 'history' ? 'Could not load recent listening.' : 'Could not load this batch from YouTube Music.'}
            </p>
          {:else if homeDiscovery.hasMore && !connectivity.online}
            <p role="status" class="text-sm text-zinc-400">Connect to the internet to load more tracks.</p>
          {:else if !discovery.length && homeDiscovery.hasMore}
            <p role="status" class="text-sm text-zinc-400">No new tracks in this batch.</p>
          {/if}
          {#if homeDiscovery.error === 'history'}
            <button type="button" class="button-secondary" onclick={() => void homeDiscovery.start()}>Retry</button>
          {:else if homeDiscovery.hasMore}
            <button type="button" class="button-secondary" disabled={homeDiscovery.pending || !connectivity.online}
              onclick={() => void homeDiscovery.loadMore()}>{homeDiscovery.error === 'radio' ? 'Try again' : 'Load More'}</button>
          {/if}
        {/snippet}
      </HomeTracks>
    {/if}
    <HomeTracks title="Rediscover Your Collection" items={shelves.rediscover} />
    <HomeTracks title="Recently Added" items={shelves.added} />
    {#if loaded && !subscribed && !pinned.length && ![shelves.recent, shelves.onRepeat, discovery, shelves.rediscover, shelves.added, shelves.mixes].some((shelf) => shelf.length)}
      <section aria-label="Find music" class="panel flex flex-col items-start gap-3">
        <p class="text-sm text-zinc-400">Find tracks and artists to start listening.</p>
        <a href="/explore" class="button-primary"><Compass class="size-4" />Explore music</a>
      </section>
    {/if}
    {#if week && week.current.listenedMs > 0}
      <section class="panel space-y-3" aria-label="Your Listening This Week">
        <h3 class="text-lg font-semibold">Your Listening This Week</h3>
        <dl class="grid grid-cols-3 gap-2">
          {#each [
            { label: 'Time listened', value: listeningTime(week.current.listenedMs) },
            { label: 'Tracks heard', value: week.current.uniqueTracks },
            { label: 'Active days', value: week.current.activeDays },
          ] as metric (metric.label)}
            <div class="min-w-0"><dt class="text-xs text-zinc-400">{metric.label}</dt><dd class="font-medium">{metric.value}</dd></div>
          {/each}
        </dl>
        {#if week.completedDays && week.previous && week.previous.listenedMs > 0}
          <p class="text-xs text-zinc-400">{listeningTime(week.completedDays.listenedMs)} this week vs
            {listeningTime(week.previous.listenedMs)} on the same days last week. Today is excluded from this comparison.</p>
        {/if}
        {#if home.taste?.genre || home.taste?.mood}
          <dl class="grid gap-3 border-t border-zinc-800 pt-3 sm:grid-cols-2" aria-label="Weekly audio trends">
            {#each [
              { label: 'Top genres', category: 'genre', trend: home.taste.genre },
              { label: 'Top audio moods', category: 'mood', trend: home.taste.mood },
            ] as { label, category, trend } (category)}
              {#if trend}
                <div class="min-w-0">
                  <dt class="text-xs text-zinc-400">{label}</dt>
                  <dd>
                    <ul class="flex flex-wrap gap-1.5" aria-label={label}>
                      {#each trend.labels as tag (tag)}
                        <li class="max-w-full break-words rounded-full border border-zinc-800 px-2.5 py-1 text-xs font-medium">{tag}</li>
                      {/each}
                    </ul>
                  </dd>
                  <dd class="text-xs text-zinc-400">{trend.coveragePercent}% of listening had {category} tags</dd>
                </div>
              {/if}
            {/each}
          </dl>
        {/if}
      </section>
    {/if}
  </div>
</div>
