import { afterEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { invoke } from '@tauri-apps/api/core';
import PlayerBar from './PlayerBar.svelte';
import { player } from './player.svelte';
import { queue } from './queue.svelte';
import { library } from '$lib/stores/library.svelte';
import { desktop } from '$lib/stores/desktop.svelte';
import { contextMenu } from '$lib/stores/contextMenu.svelte';

const originalWidth = window.innerWidth;
afterEach(() => {
  window.innerWidth = originalWidth;
  queue.isDrawerOpen = false;
  desktop.mini = false;
  contextMenu.close();
});

it.each([false, true])('opens shared track actions in the bar with mini mode %s', async (mini) => {
  window.innerWidth = mini ? 320 : 1024;
  desktop.mini = mini;
  queue.currentTrack = null;
  render(PlayerBar);
  const actions = screen.getByRole('button', { name: 'Track actions' });
  expect(actions).toBeDisabled();
  const track = {
    id: 'youtube:actions1234',
    youtubeId: 'actions1234',
    source: 'youtube' as const,
    title: 'Current song',
    duration: 30,
    inLibrary: true,
  };
  queue.currentTrack = track;
  await waitFor(() => expect(actions).toBeEnabled());
  expect(screen.getByRole('button', { name: 'Toggle Queue' }).nextElementSibling).toBe(actions);
  await fireEvent.click(actions);
  expect(contextMenu.isOpen).toBe(true);
  expect(contextMenu.items.map((item) => item.label)).toEqual(
    expect.arrayContaining(['Track details', 'Add to playlist', 'Queue Next', 'Queue Last']),
  );
  expect(queue.currentTrack).toMatchObject(track);
  expect(desktop.mini).toBe(mini);
});

it('opens the compact player without changing playback and requests dismissal with Escape', async () => {
  window.innerWidth = 375;
  const track = {
    id: 'youtube:mobile12345',
    youtubeId: 'mobile12345',
    source: 'youtube' as const,
    title: 'Mobile song',
    duration: 30,
  };
  queue.currentTrack = track;
  const onopen = vi.fn(),
    onclose = vi.fn();
  const { rerender } = render(PlayerBar, { onopen, onclose });
  await fireEvent.click(screen.getByRole('button', { name: 'Open full player' }));
  expect(onopen).toHaveBeenCalledOnce();
  expect(queue.currentTrack).toMatchObject(track);
  await rerender({ onopen, onclose, expanded: true });
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Close full player' })).toHaveFocus(),
  );
  await fireEvent.keyDown(screen.getByRole('dialog', { name: 'Now playing' }), { key: 'Escape' });
  expect(onclose).toHaveBeenCalledOnce();
});

it('keeps the tablet bar complete without an expanded panel, and enables it on phones', async () => {
  window.innerWidth = 768;
  queue.currentTrack = {
    id: 'youtube:tablet12345',
    youtubeId: 'tablet12345',
    source: 'youtube',
    title: 'Tablet',
    duration: 30,
  };
  const onopen = vi.fn();
  render(PlayerBar, { onopen });
  const footer = screen.getByLabelText('Music player');
  expect(screen.getByRole('slider', { name: 'Volume' })).toBeInTheDocument();
  expect(footer).not.toHaveClass('compact');
  expect(screen.queryByRole('button', { name: 'Open full player' })).toBeNull();
  window.innerWidth = 375;
  await fireEvent(window, new Event('resize'));
  expect(footer).toHaveClass('compact');
  await fireEvent.click(screen.getByRole('button', { name: 'Open full player' }));
  expect(onopen).toHaveBeenCalledOnce();
});

it('opens and toggles the queue without closing the expanded player or changing playback', async () => {
  window.innerWidth = 375;
  queue.currentTrack = {
    id: 'youtube:queue123456',
    youtubeId: 'queue123456',
    source: 'youtube',
    title: 'Queued song',
    duration: 30,
  };
  queue.isDrawerOpen = false;
  const track = queue.currentTrack;
  const onclose = vi.fn();
  render(PlayerBar, { expanded: true, onclose });
  expect(screen.queryByRole('slider', { name: 'Volume' })).toBeNull();
  expect(screen.getByRole('button', { name: 'Toggle Queue' }).parentElement).toContainElement(
    screen.getByRole('button', { name: 'Add to favorites' }),
  );
  await fireEvent.click(screen.getByRole('button', { name: 'Toggle Queue' }));
  expect(queue.isDrawerOpen).toBe(true);
  expect(onclose).not.toHaveBeenCalled();
  expect(screen.getByRole('dialog', { name: 'Now playing' })).toHaveClass('expanded');
  expect(queue.currentTrack).toMatchObject(track);
  await fireEvent.click(screen.getByRole('button', { name: 'Toggle Queue' }));
  expect(queue.isDrawerOpen).toBe(false);
  expect(onclose).not.toHaveBeenCalled();
});

it('updates one availability indicator without replacing the current track', async () => {
  const track = {
    id: 'youtube:status12345',
    youtubeId: 'status12345',
    source: 'youtube' as const,
    title: 'Status song',
    duration: 30,
    inLibrary: false,
    downloaded: false,
  };
  queue.currentTrack = track;
  library.applyTrack({ ...track, filePath: '/cache/hash.m4a' });
  render(PlayerBar);
  // A playback cache path alone does not imply Library or offline membership.
  expect(screen.queryByRole('img', { name: 'In Collections' })).toBeNull();
  expect(screen.queryByRole('img', { name: 'Available offline' })).toBeNull();
  library.applyTrack({ ...track, inLibrary: true });
  await waitFor(() => expect(screen.getByRole('img', { name: 'In Collections' })).toBeVisible());
  expect(screen.getByRole('heading', { level: 3 })).toContainElement(
    screen.getByRole('img', { name: 'In Collections' }),
  );
  library.applyTrack({ ...track, inLibrary: true, downloaded: true });
  await waitFor(() => expect(screen.getByRole('img', { name: 'Available offline' })).toBeVisible());
  expect(screen.queryByRole('img', { name: 'In Collections' })).toBeNull();
  library.applyTrack(track);
  await waitFor(() => expect(screen.queryByRole('img', { name: 'Available offline' })).toBeNull());
  expect(screen.queryByRole('img', { name: 'In Collections' })).toBeNull();
  expect(queue.currentTrack).toMatchObject(track);
});

it('reads managed sidecar artwork after the current stream is downloaded', async () => {
  const track = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    title: 'Song',
    duration: 30,
  };
  queue.currentTrack = track;
  library.applyTrack(track);
  vi.mocked(invoke).mockResolvedValue('data:image/png;base64,Y292ZXI=');
  render(PlayerBar);
  expect(screen.queryByAltText('Album art')).toBeNull();
  library.applyTrack({
    ...track,
    filePath: '/managed/hash.m4a',
    downloaded: true,
    inLibrary: true,
  });
  await waitFor(() =>
    expect(screen.getByAltText('Album art')).toHaveAttribute(
      'src',
      'data:image/png;base64,Y292ZXI=',
    ),
  );
  expect(invoke).toHaveBeenCalledWith('library_cover', { youtubeId: 'abcdefghijk' });
  expect(vi.mocked(invoke).mock.calls.some(([name]) => name === 'get_track_cover')).toBe(false);
});

it('uses Unknown Artist for absent and blank metadata and displays only the music title', async () => {
  const track = {
    id: 'youtube:unknown1234',
    youtubeId: 'unknown1234',
    source: 'youtube' as const,
    title: 'Music Title',
    rawTitle: 'Hidden Source Title',
    duration: 30,
  };
  queue.currentTrack = track;
  render(PlayerBar);
  expect(screen.getByText('Unknown Artist')).toBeInTheDocument();
  expect(screen.getByText('Music Title')).toBeInTheDocument();
  expect(screen.queryByText('Hidden Source Title')).toBeNull();
  queue.currentTrack = { ...track, artist: '   ' };
  await waitFor(() => expect(screen.getByText('Unknown Artist')).toBeInTheDocument());
});

it('uses the same fractional position for the thumb and fill during playback and scrubbing', async () => {
  const track = {
    id: 'youtube:progress123',
    youtubeId: 'progress123',
    source: 'youtube' as const,
    title: 'Song',
    duration: 18.4,
  };
  queue.currentTrack = track;
  const expectedTrack = queue.currentTrack;
  player.currentTime = 10.4;
  const seek = vi.spyOn(queue, 'seek').mockResolvedValue(true);
  try {
    render(PlayerBar);
    const slider = screen.getByRole<HTMLInputElement>('slider', { name: 'Track progress' });
    const progress = () => Number.parseFloat(slider.style.getPropertyValue('--progress'));
    expect(slider.valueAsNumber).toBe(10.4);
    expect(progress()).toBeCloseTo((10.4 / track.duration) * 100);
    expect(screen.getByText('0:10')).toBeInTheDocument();

    await fireEvent.input(slider, { target: { value: '2.6' } });
    player.currentTime = 20;
    await waitFor(() => expect(progress()).toBeCloseTo((2.6 / track.duration) * 100));
    expect(slider.valueAsNumber).toBe(2.6);
    expect(screen.getByText('0:02')).toBeInTheDocument();
    await fireEvent.change(slider);
    expect(seek).toHaveBeenCalledExactlyOnceWith(2.6, expectedTrack);
    expect(slider.valueAsNumber).toBe(track.duration);
    expect(progress()).toBe(100);
  } finally {
    player.currentTime = 0;
  }
});

it('keeps a seek in progress when displayed metadata and availability change', async () => {
  const track = {
    id: 'youtube:editsong123', youtubeId: 'editsong123', source: 'youtube' as const,
    title: 'Old title', artist: 'Old artist', duration: 30,
  };
  queue.currentTrack = track;
  const occurrence = queue.currentTrack;
  const seek = vi.spyOn(queue, 'seek').mockResolvedValue(true);
  render(PlayerBar);
  const slider = screen.getByRole<HTMLInputElement>('slider', { name: 'Track progress' });
  await fireEvent.input(slider, { target: { value: '8.5' } });
  library.applyTrack({ ...track, title: 'New title', artist: 'New artist', downloaded: true });
  await waitFor(() => expect(screen.getByRole('heading', { name: /New title/ })).toBeVisible());
  expect(screen.getByText('New artist')).toBeVisible();
  expect(slider.valueAsNumber).toBe(8.5);
  await fireEvent.change(slider);
  expect(seek).toHaveBeenCalledExactlyOnceWith(8.5, occurrence);
});
