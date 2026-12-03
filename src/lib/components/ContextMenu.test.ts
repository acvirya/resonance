import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import ContextMenu from './ContextMenu.svelte';
import { contextMenu } from '$lib/stores/contextMenu.svelte';

it('focuses menu actions, navigates with arrow keys, and dismisses with Escape', async () => {
  contextMenu.open(new MouseEvent('click'), [
    { label: 'Queue Next', action: vi.fn() },
    { label: 'Queue Last', action: vi.fn() },
  ]);
  render(ContextMenu);
  const first = screen.getByRole('menuitem', { name: 'Queue Next' });
  const last = screen.getByRole('menuitem', { name: 'Queue Last' });
  await vi.waitFor(() => expect(first).toHaveFocus());
  await fireEvent.keyDown(first, { key: 'ArrowUp' });
  expect(last).toHaveFocus();
  await fireEvent.keyDown(last, { key: 'Home' });
  expect(first).toHaveFocus();
  await fireEvent.keyDown(first, { key: 'Escape' });
  expect(contextMenu.isOpen).toBe(false);
});

it('runs a chosen action once and closes the menu', async () => {
  const action = vi.fn();
  contextMenu.open(new MouseEvent('click'), [{ label: 'Download', action }]);
  render(ContextMenu);
  await fireEvent.click(screen.getByRole('menuitem'));
  expect(action).toHaveBeenCalledOnce();
  expect(contextMenu.isOpen).toBe(false);
});

it('keeps the clicked playlist submenu open when hovering a sibling', async () => {
  contextMenu.open(new MouseEvent('click'), [
    { label: 'Add to playlist', playlistTracks: [], action: vi.fn() },
    { label: 'Queue Next', action: vi.fn() },
  ]);
  render(ContextMenu);
  const trigger = screen.getByRole('menuitem', { name: 'Add to playlist' });
  const sibling = screen.getByRole('menuitem', { name: 'Queue Next' });
  await fireEvent.pointerEnter(trigger, { pointerType: 'mouse' });
  expect(trigger).toHaveAttribute('aria-expanded', 'true');
  await fireEvent.pointerEnter(sibling, { pointerType: 'mouse' });
  expect(trigger).toHaveAttribute('aria-expanded', 'false');
  await fireEvent.click(trigger);
  await fireEvent.pointerEnter(sibling, { pointerType: 'mouse' });
  expect(trigger).toHaveAttribute('aria-expanded', 'true');
  contextMenu.close();
});

it('skips disabled actions when focusing and navigating the menu', async () => {
  const download = vi.fn();
  contextMenu.open(new MouseEvent('click'), [
    { label: 'Download', disabled: true, action: download },
    { label: 'Queue Next', action: vi.fn() },
    { label: 'Queue Last', action: vi.fn() },
  ]);
  render(ContextMenu);
  const first = screen.getByRole('menuitem', { name: 'Queue Next' });
  const disabled = screen.getByRole('menuitem', { name: 'Download' });
  await vi.waitFor(() => expect(first).toHaveFocus());
  expect(disabled).toBeDisabled();
  await fireEvent.click(disabled);
  expect(download).not.toHaveBeenCalled();
  await fireEvent.keyDown(first, { key: 'ArrowUp' });
  expect(screen.getByRole('menuitem', { name: 'Queue Last' })).toHaveFocus();
  await fireEvent.keyDown(document.activeElement!, { key: 'Home' });
  expect(first).toHaveFocus();
});
