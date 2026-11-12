import { render, screen, fireEvent } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { editor } from '$lib/stores/editor.svelte';
import TagEditor from './TagEditor.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { library } from '$lib/stores/library.svelte';
import Toasts from './Toasts.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
afterEach(() => toasts.clear());

it('saves a typed edit over IPC and closes only after success', async () => {
  const track = {
    id: 'x',
    title: 'Old',
    rawTitle: 'Source Music Title',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    duration: 1,
    filePath: '/x.wav',
  };
  editor.track = track;
  playlists.items = [];
  const playlistId = playlists.create('Tags');
  playlists.add(playlistId, track);
  library.recordPlay(track);
  vi.mocked(invoke).mockResolvedValue({ ...track, title: 'New' });
  render(TagEditor);
  expect(screen.queryByLabelText(/raw|uploader/i)).toBeNull();
  expect(screen.queryByDisplayValue('Source Music Title')).toBeNull();
  await fireEvent.input(screen.getByLabelText('Title'), { target: { value: 'New' } });
  await fireEvent.click(screen.getByText('Save metadata'));
  expect(invoke).toHaveBeenCalledWith(
    'library_action',
    expect.objectContaining({
      action: 'metadata',
      track: expect.objectContaining({
        title: 'New',
        rawTitle: 'Source Music Title',
        youtubeId: 'abcdefghijk',
      }),
    }),
  );
  await vi.waitFor(() => expect(editor.track).toBeNull());
  expect(playlists.items[0].tracks[0].title).toBe('New');
  expect(library.recentTracks[0].title).toBe('New');
});

it('focuses the editor, traps keyboard focus and dismisses on Escape', async () => {
  editor.track = {
    id: 'x',
    title: 'Old',
    youtubeId: 'abcdefghijk',
    source: 'youtube',
    duration: 1,
    filePath: '/x.wav',
  };
  render(TagEditor);
  const title = screen.getByLabelText('Title');
  expect(title).toHaveFocus();
  await fireEvent.keyDown(title, { key: 'Tab', shiftKey: true });
  expect(screen.getByText('Cancel')).toHaveFocus();
  await fireEvent.keyDown(screen.getByText('Cancel'), { key: 'Escape' });
  expect(editor.track).toBeNull();
});
it('keeps the editor open and displays a failed write in a dismissible toast', async () => {
  editor.track = {
    id: 'x',
    title: 'Old',
    youtubeId: 'abcdefghijk',
    source: 'youtube',
    duration: 1,
    filePath: '/x.wav',
  };
  vi.mocked(invoke).mockRejectedValue('read only');
  render(TagEditor);
  render(Toasts);
  await fireEvent.click(screen.getByText('Save metadata'));
  expect(await screen.findByRole('alert')).toHaveTextContent('read only');
  expect(screen.getByRole('dialog').querySelector('[role="alert"]')).toBeNull();
  expect(editor.track).not.toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Dismiss notification' }));
  expect(screen.queryByRole('alert')).toBeNull();
});
