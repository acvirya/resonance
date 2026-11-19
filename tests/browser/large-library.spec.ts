import { navigate } from './navigation';
import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('keeps a 100,000 track catalogue bounded, searchable and navigable', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 100_000 });
  await page.goto('/collections');
  await expect(page.getByRole('navigation', { name: 'Collection pages' })).toContainText(
    '1–200 / 100000',
  );
  const list = page.getByRole('list', { name: 'Track list', exact: true });
  expect(await list.getByRole('row').count()).toBeLessThan(30);
  await page.getByRole('button', { name: 'Next page', exact: true }).click();
  await expect(page.getByRole('row').first()).toHaveAttribute('aria-label', 'Play Song 00200');
  await page.getByLabel('Search tracks').fill('Needle');
  await expect(page.getByRole('row', { name: 'Play Song 99999', exact: true })).toBeVisible();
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
  await installTauriFixture(page);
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
  const playlistEnd = page.getByRole('row', { name: 'Play Playlist 199', exact: true });
  await playlistEnd.scrollIntoViewIfNeeded();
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
  const firstBox = await first.boundingBox(),
    secondBox = await second.boundingBox();
  expect(firstBox).toBeTruthy();
  expect(secondBox).toBeTruthy();
  await page.mouse.move(firstBox!.x + 20, firstBox!.y + 20);
  await page.mouse.down();
  await page.mouse.move(secondBox!.x + 20, secondBox!.y + secondBox!.height - 4, { steps: 4 });
  await page.mouse.up();
  await expect(queue.getByRole('button').first()).toHaveAttribute('aria-label', 'Play Playlist 1');
  await queue.getByRole('button').first().focus();
  await page.keyboard.press('End');
  const last = queue.getByRole('button', { name: 'Play Playlist 4999', exact: true });
  await expect(last).toBeFocused();
  await last.click();
  await expect(last).toHaveAttribute('data-current', 'true');
});
