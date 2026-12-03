import { navigate } from './navigation';
import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('keeps keyboard navigation responsive while a distant catalogue row loads', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1500, scanDelay: 700 });
  await page.goto('/collections');
  const first = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  const last = page.getByRole('row', { name: 'Play Song 01499', exact: true });
  await first.focus();
  await page.keyboard.press('End');
  await page.keyboard.press('Home');
  await expect(first).toBeFocused();
  await page.keyboard.press('End');
  const search = page.getByRole('searchbox', { name: 'Search tracks' });
  await search.focus();
  await expect(last).toBeInViewport();
  await expect(search).toBeFocused();
});

test('keeps a 100,000 track catalogue bounded, selectable, searchable and navigable', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 100_000, platform: 'windows' });
  await page.goto('/collections');
  const list = page.getByRole('list', { name: 'Track list', exact: true });
  await expect(list.getByRole('row').first()).toHaveAttribute('aria-label', 'Play Song 00000');
  await list.getByRole('row').first().press('Control+a');
  await expect(list.getByRole('row').first()).toHaveAttribute('aria-selected', 'true');
  const main = page.locator('main');
  await main.evaluate((node) => {
    node.scrollTop = 5008 * 64;
  });
  await expect(list.getByRole('row', { name: 'Play Song 05008', exact: true })).toBeInViewport();
  await main.evaluate((node) => {
    node.scrollTop = node.scrollHeight;
  });
  const last = list.getByRole('row', { name: 'Play Song 99999', exact: true });
  await expect(last).toBeInViewport({ ratio: 1 });
  await expect(last).toHaveAttribute('aria-selected', 'true');
  expect(await list.getByRole('row').count()).toBeLessThan(30);
  const offsets = await page.evaluate(() =>
    (
      window as unknown as { __calls: { command: string; args: { query: { offset: number } } }[] }
    ).__calls
      .filter((call) => call.command === 'library_query')
      .map((call) => call.args.query.offset),
  );
  expect(offsets).toEqual(expect.arrayContaining([0, 5000, 99800]));
  expect(offsets.filter((offset) => ![0, 4800, 5000, 99600, 99800].includes(offset))).toEqual([]);
  await page.getByLabel('Search tracks').fill('Needle');
  await expect(last).toBeVisible();
  await expect(last).toHaveAttribute('aria-selected', 'false');
  await page.getByLabel('Search tracks').fill('absent');
  await page.getByLabel('Search tracks').fill('Song 00001');
  await expect(page.getByRole('row', { name: 'Play Song 00001', exact: true })).toBeVisible();
  const queries = await page.evaluate(() =>
    (
      window as unknown as { __calls: { command: string; args: { query?: { limit: number } } }[] }
    ).__calls.filter((c) => c.command === 'library_query'),
  );
  expect(queries.length).toBeGreaterThan(2);
  expect(queries.every((c) => (c.args.query?.limit ?? 0) <= 200)).toBe(true);
});

test('clicking outside cancels a keyboard selection across unloaded catalogue pages', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 650, scanDelay: 350, platform: 'windows' });
  await page.goto('/collections');
  const first = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  await first.click();
  await first.press('Shift+End');
  await page.getByRole('searchbox', { name: 'Search tracks' }).click();
  const last = page.getByRole('row', { name: 'Play Song 00649', exact: true });
  await expect(last).toBeInViewport();
  await expect(last).toHaveAttribute('aria-selected', 'false');
  await last.press('Shift+ArrowUp');
  await expect(page.getByRole('row', { selected: true })).toHaveCount(2);
  await expect(last).toHaveAttribute('aria-selected', 'true');
  await last.press('Shift+ArrowDown');
  await expect(page.getByRole('row', { selected: true })).toHaveCount(1);
  await expect(last).toHaveAttribute('aria-selected', 'true');
});

test('allows navigation while a catalogue request is pending and discards stale responses', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1425, scanDelay: 1500 });
  await page.goto('/collections');
  await expect(page.getByLabel('Search tracks')).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await navigate(page, 'Collections');
  await page.getByLabel('Search tracks').fill('Song 00001');
  await expect(page.getByRole('row', { name: 'Play Song 00001', exact: true })).toBeVisible();
  await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toHaveCount(0);
});

test('virtualizes a large playlist and queue while preserving removal, playback and reordering', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await installTauriFixture(page, { platform: 'windows' });
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 5000 }, (_, i) => ({
      id: `youtube:${String(i + 10000).padStart(11, '0')}`,
      youtubeId: String(i + 10000).padStart(11, '0'),
      title: `Playlist ${i}`,
      source: 'youtube',
      duration: 30,
      filePath: `/music/${i}.wav`,
    }));
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([{ id: 'large', name: 'Large', tracks }]),
    );
  });
  await page.goto('/playlists/large');
  const list = page.getByRole('list', { name: 'Track list', exact: true });
  expect(await list.getByRole('listitem').count()).toBeLessThan(30);
  await list.getByRole('row').first().focus();
  await page.keyboard.press('End');
  const playlistEnd = page.getByRole('row', { name: 'Play Playlist 4999', exact: true });
  await expect(playlistEnd).toBeFocused();
  await expect(playlistEnd).toBeInViewport();
  await playlistEnd.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from playlist', exact: true }).click();
  await page.getByRole('button', { name: 'Play all', exact: true }).click();
  await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  const queue = page.getByRole('list', { name: 'Playing queue', exact: true });
  await expect(queue.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '4999');
  expect(await queue.getByRole('listitem').count()).toBeLessThan(30);
  // The same index contract used by the original drag/drop handler survives virtualization.
  const first = queue.getByRole('button', { name: 'Play Playlist 0', exact: true });
  const second = queue.getByRole('button', { name: 'Play Playlist 1', exact: true });
  await first.dragTo(second, {
    sourcePosition: { x: 20, y: 20 },
    targetPosition: { x: 20, y: 46 },
  });
  await expect(queue.getByRole('button').first()).toHaveAttribute('aria-label', 'Play Playlist 1');
  await queue.getByRole('button').first().focus();
  await page.keyboard.press('End');
  const last = queue.getByRole('button', { name: 'Play Playlist 4998', exact: true });
  await expect(last).toBeFocused();
  await last.dblclick();
  await expect(last).toHaveAttribute('data-current', 'true');
  await page.getByRole('button', { name: 'Dismiss playing tracks' }).click({ position: { x: 30, y: 100 } });
  await expect(queue).toHaveCount(0);
  await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  await expect(last).toHaveAttribute('data-current', 'true');
  await expect(last).toBeInViewport();
});

test('keeps selection across ranges and supports Shift selection over an unloaded range', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1500 });
  await page.goto('/collections');
  const row = (title: string) => page.getByRole('row', { name: `Play Song ${title}`, exact: true });
  await row('00000').click({ modifiers: ['Control'] });
  await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
  const main = page.locator('main');
  await main.evaluate((node) => {
    node.scrollTop = 405 * 64;
  });
  await expect(row('00408')).toBeInViewport();
  await row('00408').click({ modifiers: ['Shift'] });
  await expect(page.getByText('409 selected', { exact: true })).toBeVisible();
  await main.evaluate((node) => {
    node.scrollTop = node.scrollHeight;
  });
  await expect(row('01499')).toBeInViewport();
  await row('01499').click({ modifiers: ['Control'] });
  await expect(page.getByText('410 selected', { exact: true })).toBeVisible();
});
