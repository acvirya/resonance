import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { navigate } from './navigation';

test.describe('English UI with an Indonesian system locale', () => {
  test.use({ locale: 'id-ID' });

  test('renders app labels and search fields in English', async ({ page }) => {
    await installTauriFixture(page);
    await page.goto('/settings');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(page.getByRole('heading', { name: 'Application window' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Collection sorting' })).toBeVisible();

    await page.goto('/explore');
    await expect(page.getByPlaceholder('Search tracks or artists…')).toBeVisible();
  });
});

test('sorting and managed cache preferences live in Settings, support keyboard and persist', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await expect(page.getByLabel('Sort tracks')).toHaveCount(0);
  await page.goto('/settings');
  const sort = page.getByRole('button', { name: 'Sort tracks', exact: true });
  await sort.click();
  await expect(page.getByRole('option', { name: 'Title' })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(sort).toHaveText('Artist');
  await expect(sort).toBeFocused();
  await expect(page.getByRole('button', { name: 'Download format' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Add folder' })).toHaveCount(0);
  await page.reload();
  await expect(sort).toHaveText('Artist');
  await expect(page.getByLabel('Enable online audio cache')).toBeChecked();
  await expect(page.getByLabel('Cached track limit')).toHaveValue('500');
  await page.getByLabel('Cached track limit').fill('0');
  await page.getByLabel('Enable online audio cache').uncheck();
  await page.reload();
  await expect(page.getByLabel('Cached track limit')).toHaveValue('0');
  await expect(page.getByLabel('Enable online audio cache')).not.toBeChecked();
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (
            window as unknown as { __calls: { command: string; args: { options?: unknown } }[] }
          ).__calls
            .filter((c) => c.command === 'configure_audio_cache')
            .at(-1)?.args.options,
      ),
    )
    .toEqual({ enabled: false, limit: 0, maxBytes: 5 * 1024 ** 3 });

  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(page.getByLabel('Download preferences')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Play all results' })).toHaveCount(0);
});

test('clear cache reports progress and preserves downloaded tracks and playback', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await installTauriFixture(page, { cacheTracks: 3, cacheClearDelay: 500 });
  await page.goto('/collections');
  const row = page
    .getByRole('listitem')
    .filter({ has: page.getByRole('row', { name: /YouTube Fixture/ }) });
  await row.getByRole('row').click();
  await row.getByRole('button', { name: 'Actions for YouTube Fixture' }).click();
  await page.getByRole('menuitem', { name: 'Download YouTube Fixture', exact: true }).click();
  await expect(row.getByRole('img', { name: 'Available offline' })).toBeVisible();
  await navigate(page, 'Settings');
  const cache = page.getByRole('region', { name: 'Online audio cache' });
  await expect(cache.getByRole('status')).toContainText('3 tracks cached');
  const clear = cache.getByRole('button', { name: 'Clear audio cache' });
  await clear.click();
  await expect(clear).toBeDisabled();
  await expect(clear).toHaveAttribute('aria-busy', 'true');
  await expect(cache.getByRole('status')).toContainText('0 tracks cached');
  await expect(clear).toBeEnabled();
  await expect(page.getByLabel('Enable online audio cache')).toBeChecked();
  await expect(page.getByLabel('Cached track limit')).toHaveValue('500');
  await expect(
    page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
  ).toBeVisible();
  await navigate(page, 'Collections');
  await expect(row.getByRole('img', { name: 'Available offline' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Collections', exact: true })).toBeVisible();
});

test('clear cache errors use a toast and allow retry without clearing displayed usage', async ({
  page,
}) => {
  await installTauriFixture(page, { cacheTracks: 2, cacheClearFailures: 1 });
  await page.goto('/settings');
  const cache = page.getByRole('region', { name: 'Online audio cache' });
  await expect(cache.getByRole('status')).toContainText('2 tracks cached');
  const clear = cache.getByRole('button', { name: 'Clear audio cache' });
  await clear.click();
  await expect(page.getByRole('alert')).toContainText('Storage busy');
  await expect(cache.getByRole('status')).toContainText('2 tracks cached');
  await expect(clear).toBeEnabled();
  await clear.click();
  await expect(cache.getByRole('status')).toContainText('0 tracks cached');
});

test('Settings volume updates the player immediately, stays synchronized and survives reload', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await navigate(page, 'Settings');
  const slider = page.getByRole('slider', { name: 'Playback volume', exact: true });
  const footer = page.locator('footer');
  await slider.fill('35');
  await expect(page.locator('output[for="settings-volume"]')).toHaveText('35%');
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await page.setViewportSize({ width: 768, height: 900 });
  await expect(footer.getByRole('slider', { name: 'Volume', exact: true })).toHaveValue('35');
  await footer.getByRole('slider', { name: 'Volume', exact: true }).fill('60');
  await expect(slider).toHaveValue('60');
  await footer.getByRole('button', { name: 'Mute', exact: true }).click();
  await expect(slider).toHaveValue('0');
  await slider.focus();
  await slider.press('ArrowRight');
  await expect(footer.getByRole('slider', { name: 'Volume', exact: true })).toHaveValue('1');
  await slider.fill('35');
  await page.reload();
  await expect(slider).toHaveValue('35');
  await expect(footer.getByRole('slider', { name: 'Volume', exact: true })).toHaveValue('35');
});
