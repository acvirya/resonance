import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { library } from '$lib/stores/library.svelte';
import * as actions from '$lib/services/track-batch';
import RemoveFromLibrary from './RemoveFromLibrary.svelte';

const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Saved song',
  duration: 10,
  inLibrary: true,
};
afterEach(() => {
  library.pendingRemoval = null;
  vi.restoreAllMocks();
});

it('explains all effects, initially focuses Cancel, traps focus and cancels without deletion', async () => {
  const remove = vi.spyOn(actions, 'removeTrack').mockResolvedValue(true);
  library.pendingRemoval = track;
  render(RemoveFromLibrary);
  expect(screen.getByRole('alertdialog')).toHaveAccessibleDescription(
    /Favorites, and all playlists\. Its downloads,\s*cached audio, saved artwork, and recommendation data/,
  );
  const cancel = screen.getByRole('button', { name: 'Cancel' });
  expect(cancel).toHaveFocus();
  const close = screen.getByRole('button', { name: 'Close dialog' });
  const confirm = screen.getByRole('button', { name: 'Remove from Collections' });
  close.focus();
  await fireEvent.keyDown(close, { key: 'Tab', shiftKey: true });
  expect(confirm).toHaveFocus();
  await fireEvent.keyDown(confirm, { key: 'Escape' });
  expect(library.pendingRemoval).toBeNull();
  expect(remove).not.toHaveBeenCalled();
});

it('prevents duplicate submissions and closes only after a successful deletion', async () => {
  let finish!: (value: boolean) => void;
  const remove = vi
    .spyOn(actions, 'removeTrack')
    .mockImplementation(() => new Promise((resolve) => (finish = resolve)));
  library.pendingRemoval = track;
  render(RemoveFromLibrary);
  await fireEvent.click(screen.getByRole('button', { name: 'Remove from Collections' }));
  expect(screen.getByRole('button', { name: 'Removing...' })).toBeDisabled();
  await fireEvent.keyDown(screen.getByRole('alertdialog'), { key: 'Escape' });
  expect(library.pendingRemoval).toEqual(track);
  finish(false);
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Remove from Collections' })).toBeEnabled(),
  );
  expect(library.pendingRemoval).toEqual(track);
  remove.mockResolvedValue(true);
  await fireEvent.click(screen.getByRole('button', { name: 'Remove from Collections' }));
  await waitFor(() => expect(library.pendingRemoval).toBeNull());
});
