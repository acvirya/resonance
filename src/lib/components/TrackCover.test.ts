import { render, screen } from '@testing-library/svelte';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import type { Track } from '$lib/types/music';
import TrackCover from './TrackCover.svelte';
import PlaylistCover from './PlaylistCover.svelte';
import { library } from '$lib/stores/library.svelte';

let enter: (() => void)[];
beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockReset();
  enter = [];
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      constructor(callback: IntersectionObserverCallback) {
        enter.push(() =>
          callback(
            [{ isIntersecting: true } as IntersectionObserverEntry],
            this as unknown as IntersectionObserver,
          ),
        );
      }
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const song = (path: string): Track => ({
  id: path,
  filePath: path,
  title: path,
  source: 'youtube',
  youtubeId: path,
  duration: 1,
  hasEmbeddedCover: true,
});
async function visible() {
  enter.at(-1)!();
  await vi.advanceTimersByTimeAsync(80);
  await tick();
}

it('updates a mounted playlist cover when its selected track is downloaded or removed', async () => {
  const track = song('playlist-art');
  const artwork = { ...track, filePath: undefined, hasLocalCover: false };
  const playlist = { id: 'p', name: 'Mix', tracks: [], artwork };
  vi.mocked(invoke).mockResolvedValue('data:image/png;base64,playlist');
  render(PlaylistCover, { playlist });
  expect(enter).toHaveLength(0);
  library.applyTrack({ ...track, downloaded: true });
  await tick();
  expect(enter).toHaveLength(1);
  await visible();
  expect(screen.getByRole('img')).toHaveAttribute('src', 'data:image/png;base64,playlist');
  library.applyTrack({ ...track, filePath: undefined, downloaded: false });
  await tick();
  expect(screen.queryByRole('img')).toBeNull();
});

it('loads local metadata artwork without requiring the audio path', async () => {
  const track = { ...song('metadata-cover'), filePath: undefined };
  vi.mocked(invoke).mockResolvedValue('data:image/png;base64,metadata');
  render(TrackCover, { track, hasLocalCover: true });
  expect(invoke).not.toHaveBeenCalled();
  await visible();
  expect(screen.getByRole('img')).toHaveAttribute('src', 'data:image/png;base64,metadata');
});

it('loads covers lazily and updates the artwork when the player changes track', async () => {
  vi.mocked(invoke).mockImplementation(
    async (_, args) => `data:image/png;base64,${(args as { youtubeId: string }).youtubeId}`,
  );
  const { rerender } = render(TrackCover, { track: song('first-player-cover') });
  expect(invoke).not.toHaveBeenCalled();
  await visible();
  expect(screen.getByRole('img')).toHaveAttribute(
    'src',
    'data:image/png;base64,first-player-cover',
  );
  await rerender({ track: song('second-player-cover') });
  expect(screen.queryByRole('img')).toBeNull();
  await visible();
  expect(screen.getByRole('img')).toHaveAttribute(
    'src',
    'data:image/png;base64,second-player-cover',
  );
  expect(invoke).toHaveBeenCalledTimes(2);
});

it('ignores an old in-flight cover and cancels a row removed before its read starts', async () => {
  let finish!: (cover: string) => void;
  vi.mocked(invoke).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const { rerender, unmount } = render(TrackCover, { track: song('slow-player-cover') });
  await visible();
  await rerender({
    track: {
      ...song('remote-cover'),
      filePath: undefined,
      coverUrl: 'https://example.com/new.png',
    },
  });
  finish('data:image/png;base64,old');
  await tick();
  await tick();
  expect(screen.getByRole('img')).toHaveAttribute('src', 'https://example.com/new.png');
  await rerender({ track: song('removed-cover') });
  enter.at(-1)!();
  unmount();
  await vi.advanceTimersByTimeAsync(100);
  expect(invoke).toHaveBeenCalledTimes(1);
});

it('waits for a local cover before falling back to a video thumbnail without saved artwork', async () => {
  vi.mocked(invoke).mockResolvedValueOnce(null);
  render(TrackCover, { track: song('abcdefghijk'), thumbnailWithoutSource: true });
  expect(screen.queryByRole('img')).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
  await visible();
  expect(screen.getByRole('img')).toHaveAttribute(
    'src',
    'https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg',
  );
});
