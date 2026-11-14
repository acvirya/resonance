import { expect, it, vi } from 'vitest';
import { ContextMenuStore } from './contextMenu.svelte';

it('ignores a queued scroll at opening but closes when its anchor actually moves', () => {
  const store = new ContextMenuStore();
  const button = document.createElement('button');
  document.body.append(button);
  let top = 100;
  vi.spyOn(button, 'getBoundingClientRect').mockImplementation(
    () =>
      ({
        top,
        left: 40,
        bottom: top + 44,
      }) as DOMRect,
  );
  button.onclick = (event) => store.open(event, []);
  button.click();
  expect(store.x).toBe(40);
  expect(store.y).toBe(144);
  store.closeIfAnchorMoved();
  expect(store.isOpen).toBe(true);
  top = 80;
  store.closeIfAnchorMoved();
  expect(store.isOpen).toBe(false);
  button.remove();
});
it('a closing drawer only dismisses its own menu, preserving a newer title bar menu', () => {
  const store = new ContextMenuStore();
  const drawer = document.createElement('div'),
    inside = document.createElement('button'),
    title = document.createElement('button');
  drawer.append(inside);
  document.body.append(drawer, title);
  for (const button of [inside, title]) button.onclick = (event) => store.open(event, []);
  inside.click();
  store.closeWithin(drawer);
  expect(store.isOpen).toBe(false);
  title.click();
  store.closeWithin(drawer);
  expect(store.isOpen).toBe(true);
  drawer.remove();
  title.remove();
});
