import { navigate } from './navigation';
import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('searches Music, plays real browser audio, favorites and downloads into the library', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await expect(page.getByRole('checkbox')).toHaveCount(0);
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('row', { name: 'Play Online Fixture', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause Online Fixture' })).toBeVisible();
  await page.getByRole('row', { name: 'Pause Online Fixture' }).click();
  await expect(page.getByRole('row', { name: 'Resume Online Fixture' })).toBeVisible();
  await page.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Online Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Downloads', exact: true }).click();
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  await expect(page.getByRole('list', { name: 'Download jobs', exact: true })).toContainText(
    'completed',
  );
  await expect(page.getByRole('list', { name: 'Download jobs', exact: true })).not.toContainText(
    '/private/',
  );
  const calls = await page.evaluate(
    () =>
      (window as unknown as { __calls: { command: string; args: Record<string, unknown> }[] })
        .__calls,
  );
  expect(calls).toContainEqual({
    command: 'search_online',
    args: { query: 'fixture' },
  });
  await navigate(page, 'Collections');
  await expect(page.getByRole('row', { name: 'Resume Online Fixture', exact: true })).toHaveCount(
    1,
  );
  await page.reload();
  await navigate(page, 'Favorites');
  await expect(page.getByRole('row', { name: 'Resume Online Fixture', exact: true })).toBeVisible();
});

test('surfaces online failures and tool diagnostics and permits retry', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('offline');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('Network unavailable');
  await page.getByLabel('Search online').fill('retry');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Check online tools' }).click();
  await expect(page.getByText('fixture-version', { exact: false })).toBeVisible();
  await expect(page.getByText('FFmpeg missing', { exact: false })).toBeVisible();
});

test('automatically recovers from denied audio and enriches the player from Music', async ({
  page,
}) => {
  await installTauriFixture(page, { failPrimaryStream: true, metadataTitle: 'Exact Music Title' });
  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('row', { name: 'Play Exact Music Title', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause Exact Music Title' })).toBeVisible();
  await expect(
    page.locator('footer').getByText('Exact Music Title', { exact: true }),
  ).toBeVisible();
  const calls = await page.evaluate(
    () =>
      (window as unknown as { __calls: { command: string; args: Record<string, unknown> }[] })
        .__calls,
  );
  expect(calls.filter(({ command }) => command === 'resolve_stream')).toEqual([
    { command: 'resolve_stream', args: { youtubeId: 'abcdefghijk' } },
    { command: 'resolve_stream', args: { youtubeId: 'abcdefghijk', excludedProvider: 'yt-dlp' } },
  ]);
});

test('audio preparation uses the play button spinner without inserting a page banner', async ({
  page,
}) => {
  await installTauriFixture(page, { playbackDelay: 1500 });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const preparing = page
    .locator('footer')
    .getByRole('button', { name: 'Preparing audio', exact: true });
  await expect(preparing).toHaveAttribute('aria-busy', 'true');
  await expect(page.locator('main')).not.toContainText('Menyiapkan audio');
  await expect(
    page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
  ).toBeVisible();
});
