<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { Compass, Play } from 'lucide-svelte';
  import { onMount } from 'svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import PlaylistCover from '$lib/components/PlaylistCover.svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import { player } from '$lib/playback/player.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import HomeTracks from '$lib/recommendation/HomeTracks.svelte';
  import HomeMixes from '$lib/recommendation/HomeMixes.svelte';
  import { home, homeMixKey, homeMixes, listeningTime, pickHomeTracks, rediscoverReason } from '$lib/recommendation/home.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';

  let timestamp = $state(Date.now());
  let loaded = $state(false);
  const day = $derived(new Date(timestamp).toDateString());
  const pinned = $derived(playlists.items.filter((playlist) => playlist.pinned).slice(0, 6));
  const active = $derived(queue.currentTrack ?? queue.queue[0] ?? null);
  const shelves = $derived.by(() => {
    const seen = new Set<string>();
    if (active) seen.add(active.youtubeId ?? active.id);
    const recent = pickHomeTracks([...library.recentTracks.slice(0, 12), ...(home.catalogue?.recent ?? [])]
      .map((track) => ({ track })), seen);
    const onRepeat = pickHomeTracks((home.listening?.onRepeat ?? []).map((track) => ({ track })), seen);
    const rediscover = pickHomeTracks((home.listening?.rediscover ?? []).flatMap(({ track, lastPlayedAt }) => {
      const current = library.snapshot(track);
      return current.inLibrary ? [{ track: current, reason: rediscoverReason(lastPlayedAt, timestamp) }] : [];
    }), seen);
    const mixPriority = new Set(seen);
    const cached = homeMixes.result;
    const hasMix = cached?.key === homeMixKey(day) && cached.mixes.length > 0;
    if (hasMix) for (const mix of cached.mixes) for (const track of mix.tracks) seen.add(track.youtubeId ?? track.id);
    const added = onRepeat.length && rediscover.length ? [] : pickHomeTracks(
      (home.catalogue?.recentlyAdded ?? []).map((track) => ({ track: library.snapshot(track) })).filter(({ track }) => track.inLibrary),
      seen,
    );
    return { recent, onRepeat, rediscover, added, mixPriority, hasMix };
  });
  const week = $derived(home.listening?.week);

  function refresh() {
    timestamp = Date.now();
    if (!isTauri()) {
      loaded = true;
      return;
    }
    void home.refreshCatalogue().finally(() => { loaded = true; });
    void home.refreshListening().then(() => {
      if (home.listening?.week.current.listenedMs) void home.refreshTaste();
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
  <div class="space-y-6 pb-4">
    {#if active || shelves.recent.length || pinned.length}
      {#if active || pinned.length}
        <section aria-label="Playback and pinned playlists" class="space-y-3">
          {#if active}
            <button type="button" class="panel flex w-full min-w-0 items-center gap-3 text-left hover:border-emerald-800 sm:max-w-md"
              onclick={() => { if (!player.isPlaying) void queue.togglePlay(); }} disabled={player.isPlaying}>
              <TrackCover track={active} thumbnailWithoutSource />
              <span class="grid min-w-0 flex-1">
                <span class="text-xs text-zinc-400">{player.isPlaying ? 'Now playing' : 'Resume playback'}</span>
                <span class="truncate font-medium">{preferences.displayTitle(active)}</span>
              </span>
              {#if !player.isPlaying}<Play class="size-4 shrink-0 text-emerald-400" />{/if}
            </button>
          {/if}
          {#if pinned.length}
            <ul aria-label="Pinned playlists" class="grid grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))] gap-2">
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
        </section>
      {/if}
      <HomeTracks title="Jump back in" items={shelves.recent} />
    {/if}
    <HomeTracks title="On Repeat" items={shelves.onRepeat} />
    <HomeTracks title="Rediscover Your Collection" items={shelves.rediscover} />
    <HomeMixes {day} {timestamp} seen={shelves.mixPriority} />
    <HomeTracks title="Recently Added" items={shelves.added} />
    {#if loaded && !active && !pinned.length && !shelves.hasMix && ![shelves.recent, shelves.onRepeat, shelves.rediscover, shelves.added].some((shelf) => shelf.length)}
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
              { label: 'Top genre', category: 'genre', trend: home.taste.genre },
              { label: 'Top audio mood', category: 'mood', trend: home.taste.mood },
            ] as { label, category, trend } (category)}
              {#if trend}
                <div class="min-w-0">
                  <dt class="text-xs text-zinc-400">{label}</dt>
                  <dd class="break-words font-medium">{trend.label}</dd>
                  <dd class="text-xs text-zinc-400">{trend.coveragePercent}% of listening had a primary {category} tag</dd>
                </div>
              {/if}
            {/each}
          </dl>
        {/if}
      </section>
    {/if}
  </div>
</div>
