import { afterEach, expect, it, vi } from 'vitest';
import { trackMenu, youtubeLinkItems } from './track-actions';
import { contextMenu } from '$lib/stores/contextMenu.svelte';
import { library } from '$lib/stores/library.svelte';
import { editor } from '$lib/stores/editor.svelte';
import { queue } from '$lib/playback/queue.svelte';
import type { Track } from '$lib/types/music';

const track: Track = {
  id: 'youtube:actions0001',
  youtubeId: 'actions0001',
  title: 'Song',
  source: 'youtube',
  duration: 30,
};
afterEach(() => {
  vi.restoreAllMocks();
  contextMenu.close();
  editor.track = null;
  library.pendingRemoval = null;
});

it('shares membership restrictions, download protection and playlist actions with Now Playing', () => {
  let member = false,
    downloaded = false;
  vi.spyOn(library, 'isInLibrary').mockImplementation(() => member);
  vi.spyOn(library, 'snapshot').mockImplementation(() => ({
    ...track,
    downloaded,
    inLibrary: member,
  }));
  const add = vi.spyOn(library, 'add').mockResolvedValue(undefined);
  const onDownload = vi.fn(),
    onRemove = vi.fn();
  const open = () => trackMenu(new MouseEvent('click'), track, { onDownload, onRemove });
  open();
  expect(contextMenu.items.some((item) => item.label === 'Edit Metadata')).toBe(false);
  contextMenu.items.find((item) => item.label === 'Add to collections')!.action();
  expect(add).toHaveBeenCalledWith(track);
  contextMenu.items.find((item) => item.label === 'Download Song')!.action();
  expect(onDownload).toHaveBeenCalledOnce();
  contextMenu.items.find((item) => item.label === 'Remove from playlist')!.action();
  expect(onRemove).toHaveBeenCalledOnce();
  expect(contextMenu.items.find((item) => item.label === 'Add to playlist')?.playlistTracks).toEqual(
    [track],
  );
  member = true;
  downloaded = true;
  open();
  const download = contextMenu.items.find((item) => item.label === 'Download Song')!;
  expect(download.disabled).toBe(true);
  download.action();
  expect(onDownload).toHaveBeenCalledOnce();
  contextMenu.items.find((item) => item.label === 'Edit Metadata')!.action();
  expect(editor.track?.id).toBe(track.id);
  member = false;
  editor.track = null;
  contextMenu.items.find((item) => item.label === 'Edit Metadata')!.action();
  expect(editor.track).toBeNull();
  member = true;
  contextMenu.items.find((item) => item.label === 'Remove from collections')!.action();
  expect(library.pendingRemoval?.id).toBe(track.id);
});

it('queues the selected track and rejects invalid sources', () => {
  const next = vi.spyOn(queue, 'queueNext').mockImplementation(() => {});
  const last = vi.spyOn(queue, 'queueLast').mockImplementation(() => {});
  trackMenu(new MouseEvent('click'), track);
  contextMenu.items.find((item) => item.label === 'Queue Next')!.action();
  contextMenu.items.find((item) => item.label === 'Queue Last')!.action();
  expect(next).toHaveBeenCalledWith(track);
  expect(last).toHaveBeenCalledWith(track);
  contextMenu.close();
  trackMenu(new MouseEvent('click'), { ...track, youtubeId: undefined });
  expect(contextMenu.isOpen).toBe(false);
});

it('opens a downloaded track’s YouTube source from the last action in web preview', () => {
  const open = vi.spyOn(window, 'open').mockReturnValue(null);
  trackMenu(new MouseEvent('click'), { ...track, downloaded: true });
  const item = contextMenu.items.at(-1)!;
  expect(item.label).toBe('Open in YouTube');
  item.action();
  expect(open).toHaveBeenCalledExactlyOnceWith(
    'https://www.youtube.com/watch?v=actions0001',
    '_blank',
    'noopener,noreferrer',
  );
});

it('offers no YouTube action for a track without a valid YouTube source', () => {
  expect(youtubeLinkItems({ ...track, youtubeId: undefined })).toEqual([]);
  expect(youtubeLinkItems({ ...track, youtubeId: 'actions0001&list=1' })).toEqual([]);
  expect(youtubeLinkItems({ ...track, source: 'local' })).toEqual([]);
});
