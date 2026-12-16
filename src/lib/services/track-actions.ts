import { invoke, isTauri } from '@tauri-apps/api/core';
import {
  CornerDownRight,
  Download,
  Ban,
  BarChart3,
  Info,
  ExternalLink,
  Library,
  ListChecks,
  ListPlus,
  Trash2,
} from 'lucide-svelte';
import { contextMenu, type ContextMenuItem } from '$lib/stores/contextMenu.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { downloads } from '$lib/downloads/downloads.svelte';
import { listeningStats } from '$lib/events/listening-stats.svelte';
import { trackDetails } from '$lib/recommendation/track-details.svelte';
import { homeMixes } from '$lib/recommendation/home.svelte';
import { editor } from '$lib/stores/editor.svelte';
import { library } from '$lib/stores/library.svelte';
import { queue } from '$lib/playback/queue.svelte';
import type { Track } from '$lib/types/music';
import { isPlayable } from './tracks';

export function youtubeLinkItems(track: Track): ContextMenuItem[] {
  if (!isPlayable(track) || !track.youtubeId) return [];
  const youtubeId = track.youtubeId;
  return [
    {
      label: 'Open in YouTube',
      icon: ExternalLink,
      action: () => {
        if (isTauri()) {
          void invoke('open_youtube_track', { youtubeId }).catch((error) => toasts.show(error));
        } else {
          window.open(
            `https://www.youtube.com/watch?v=${youtubeId}`,
            '_blank',
            'noopener,noreferrer',
          );
        }
      },
    },
  ];
}

/** Shared track actions for lists and Now Playing, with the same membership rules. */
export function trackMenu(
  event: MouseEvent,
  track: Track,
  {
    onDownload = (item: Track) => void downloads.start(item).catch((error) => toasts.show(error)),
    onRemove,
    onSelect,
    onRemoveFromQueue,
  }: {
    onDownload?: (track: Track) => void;
    onRemove?: () => void;
    onSelect?: () => void;
    onRemoveFromQueue?: () => void;
  } = {},
): void {
  const removeFromQueue = onRemoveFromQueue
    ? [{ label: 'Remove from Queue', icon: Trash2, danger: true, action: onRemoveFromQueue }]
    : [];
  const selection = onSelect ? [{ label: 'Select track', icon: ListChecks, action: onSelect }] : [];
  if (!isPlayable(track)) {
    if (selection.length || removeFromQueue.length)
      contextMenu.open(event, [...removeFromQueue, ...selection]);
    return;
  }
  const items: ContextMenuItem[] = [
    ...removeFromQueue,
    ...selection,
    {
      label: `Download ${track.title}`,
      icon: Download,
      get disabled() {
        return library.snapshot(track).downloaded === true;
      },
      action: () => {
        if (!library.snapshot(track).downloaded) onDownload(track);
      },
    },
    ...(library.snapshot(track).downloaded
      ? [
          {
            label: 'Delete download',
            icon: Trash2,
            danger: true,
            action: () => void library.deleteDownload(track),
          },
        ]
      : []),
    ...(onRemove ? [{ label: 'Remove from playlist', danger: true, action: onRemove }] : []),
    {
      label: library.isInLibrary(track) ? 'Remove from collections' : 'Add to collections',
      danger: library.isInLibrary(track),
      icon: Library,
      action: () => {
        if (library.isInLibrary(track)) library.pendingRemoval = library.snapshot(track);
        else void library.add(track);
      },
    },
    ...(library.isInLibrary(track)
      ? [
          {
            label: 'Edit Metadata',
            action: () => {
              if (library.isInLibrary(track)) editor.track = library.snapshot(track);
            },
          },
        ]
      : []),
    { label: 'Add to playlist', playlistTracks: [track], action: () => {} },
    ...(!onRemoveFromQueue ? [
      { label: 'Queue Next', icon: CornerDownRight, action: () => queue.queueNext(track) },
      { label: 'Queue Last', icon: ListPlus, action: () => queue.queueLast(track) },
    ] : []),
    ...(isTauri() && track.youtubeId ? [{
      label: 'Track details', icon: Info, action: () => (trackDetails.track = library.snapshot(track)),
    }, {
      label: 'Listening statistics', icon: BarChart3, action: () => (listeningStats.track = track),
    }] : []),
  ];
  const youtube = youtubeLinkItems(track);
  if (!isTauri() || !track.youtubeId || library.isInLibrary(track)) {
    contextMenu.open(event, [...items, ...youtube]);
    return;
  }
  const youtubeId = track.youtubeId;
  void contextMenu.openDeferred(event, async () => {
    const excluded = await invoke<boolean>('recommendation_excluded', { youtubeId }).catch(() => null);
    if (typeof excluded !== 'boolean') return [...items, ...youtube];
    return [...items, {
      label: excluded ? 'Allow in recommendations' : "Don't recommend this track",
      icon: Ban,
      action: () => void invoke('recommendation_set_excluded', { youtubeId, excluded: !excluded })
        .then(() => {
          if (!excluded) {
            queue.radio.hideLocalSuggestion(youtubeId);
            homeMixes.removeTracks([youtubeId]);
          }
        }).catch((error) => toasts.show(error)),
    }, ...youtube];
  });
}
