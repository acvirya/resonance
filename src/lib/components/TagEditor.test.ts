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
    album: 'Music source album',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    duration: 1,
    filePath: '/x.wav',
  };
  editor.track = track;
  playlists.items = [];
  const playlistId = await playlists.create('Tags');
  await playlists.changeTracks([track], 'playlist-add', playlistId);
  library.recordPlay(track);
  vi.mocked(invoke).mockResolvedValue({ ...track, title: 'New' });
  render(TagEditor);
  expect(screen.getByLabelText('Album')).toHaveValue('Music source album');
  expect(screen.queryByLabelText(/raw|uploader/i)).toBeNull();
  expect(screen.queryByDisplayValue('Source Music Title')).toBeNull();
  await fireEvent.input(screen.getByLabelText('Title'), { target: { value: 'New' } });
  await fireEvent.click(screen.getByText('Save metadata'));
  expect(invoke).toHaveBeenCalledWith('metadata_edit', {
    youtubeId: 'abcdefghijk',
    edits: { titles: [{ name: 'New', textLanguage: 'unknown' }] },
  });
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
  expect(title).not.toHaveFocus();
  expect(screen.getByRole('dialog')).toHaveFocus();
  const close = screen.getByRole('button', { name: 'Close dialog' });
  close.focus();
  await fireEvent.keyDown(close, { key: 'Tab', shiftKey: true });
  const cancel = screen.getByRole('button', { name: 'Cancel' });
  expect(cancel).toHaveFocus();
  await fireEvent.keyDown(cancel, { key: 'Escape' });
  expect(editor.track).toBeNull();
});

it('resets saved metadata without submitting the unsaved draft', async () => {
  const track = {
    id: 'youtube:abcdefghijk',
    title: 'Personal title',
    album: 'Personal album',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    duration: 1,
    metadata: {
      manual: { titles: false, artists: false, contextDescription: false, album: true },
      source: { title: 'Original title', artist: null, album: 'Original album' },
    },
  };
  editor.track = track;
  vi.mocked(invoke)
    .mockClear()
    .mockResolvedValue({
      ...track,
      title: 'Original title',
      album: 'Original album',
      metadata: undefined,
    });
  render(TagEditor);
  expect(screen.queryByDisplayValue('Original album')).toBeNull();
  await fireEvent.input(screen.getByLabelText('Title'), { target: { value: 'Draft only' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Reset metadata' }));
  expect(invoke).toHaveBeenCalledWith('metadata_reset', { youtubeId: 'abcdefghijk' });
  expect(vi.mocked(invoke).mock.calls.some(([command]) => command === 'metadata_edit')).toBe(false);
  await vi.waitFor(() => expect(editor.track).toBeNull());
});

it('requires explicit queue confirmation and keeps the editor open on failure', async () => {
  editor.track = {
    id: 'youtube:abcdefghijk',
    title: 'Personal title',
    youtubeId: 'abcdefghijk',
    source: 'youtube',
    duration: 1,
  };
  vi.mocked(invoke).mockClear().mockRejectedValueOnce('Active extraction exists');
  render(TagEditor);
  await fireEvent.click(screen.getByRole('button', { name: 'Extract with AI' }));
  const confirm = screen.getByRole('button', { name: 'Queue AI extraction' });
  expect(confirm).toHaveFocus();
  expect(invoke).not.toHaveBeenCalled();
  await fireEvent.click(confirm);
  expect(invoke).toHaveBeenCalledWith('metadata_enqueue', {
    youtubeId: 'abcdefghijk',
    replaceEdits: true,
  });
  expect(editor.track?.title).toBe('Personal title');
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
  await fireEvent.input(screen.getByLabelText('Title'), { target: { value: 'New' } });
  await fireEvent.click(screen.getByText('Save metadata'));
  expect(await screen.findByRole('alert')).toHaveTextContent('read only');
  expect(screen.getByRole('dialog').querySelector('[role="alert"]')).toBeNull();
  expect(editor.track).not.toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Dismiss notification' }));
  expect(screen.queryByRole('alert')).toBeNull();
});
