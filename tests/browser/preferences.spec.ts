import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { navigate } from './navigation';

test.describe('English UI with an Indonesian system locale', () => {
  test.use({ locale: 'id-ID' });

  test('renders app labels and search fields in English', async ({ page }) => {
    await installTauriFixture(page);
    await page.goto('/settings/general');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(page.getByRole('heading', { name: 'Application window' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Track title language' })).toBeVisible();

    await page.goto('/explore');
    await expect(page.getByPlaceholder('Search tracks or artists…')).toBeVisible();
  });
});

for (const width of [320, 1440]) {
  test(`settings align boolean controls and fields at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await installTauriFixture(page, { platform: width === 320 ? 'android' : 'windows' });
    await page.goto('/settings/storage');
    await page.locator('#cache summary').click();

    const cache = page.getByRole('region', { name: 'Online audio cache' });
    const toggle = cache.getByRole('switch', { name: 'Enable online audio cache' });
    const limit = cache.getByRole('spinbutton', { name: 'Cached track limit' });
    const toggleHelp = cache.getByText(/Reuse streamed audio/);
    const limitHelp = cache.getByText(/Keep up to 500 streamed tracks/);
    await expect(toggle).toHaveAccessibleDescription(/Reuse streamed audio/);
    await expect(limit).toHaveAccessibleDescription(/Keep up to 500 streamed tracks/);
    const toggleBounds = (await toggle.boundingBox())!;
    const toggleHelpBounds = (await toggleHelp.boundingBox())!;
    const limitBounds = (await limit.boundingBox())!;
    const limitHelpBounds = (await limitHelp.boundingBox())!;
    expect(toggleBounds.x).toBeGreaterThan(toggleHelpBounds.x + toggleHelpBounds.width);
    expect(limitBounds.y).toBeGreaterThan(limitHelpBounds.y + limitHelpBounds.height);
    expect(limitBounds.x).toBeCloseTo(limitHelpBounds.x, 0);
    expect(limitBounds.x + limitBounds.width).toBeLessThan(width);

    await page.goto('/settings/recommendation');
    const offline = page.getByRole('switch', { name: 'Enable Offline Recommendations' });
    await expect(offline).toHaveAccessibleDescription(/Home mixes and the Offline mode in Up Next/);
    if (width > 320) {
      await page.locator('#resources summary').click();
      const gpu = page.getByRole('checkbox', { name: 'Use GPU for extraction' });
      await expect(gpu).toHaveAccessibleDescription(/compatible GPU backends.*uses the CPU/);
      const gpuBounds = (await gpu.boundingBox())!;
      const labelBounds = (await page.getByText('Use GPU for extraction', { exact: true }).boundingBox())!;
      expect(gpuBounds.x).toBeGreaterThan(labelBounds.x + labelBounds.width);
    }
  });
}

test('Collections sorting cycles in the table and persists across reloads', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', trackCount: 3 });
  await page.goto('/collections');
  const date = page.getByRole('button', { name: 'Date added, sorted by Date added descending' });
  await date.click();
  await expect(page.getByRole('button', { name: 'Date added, sorted by Date added ascending' })).toBeVisible();
  await page.getByRole('button', { name: 'Sort by Title' }).click();
  await page.getByRole('button', { name: 'Title, sorted by Title ascending' }).click();
  await expect(page.getByRole('button', { name: 'Title, sorted by Title descending' })).toBeVisible();
  await page.getByRole('button', { name: 'Sort by Artist' }).click();
  await page.getByRole('button', { name: 'Artist, sorted by Artist ascending' }).click();
  await expect(page.getByRole('button', { name: 'Artist, sorted by Artist descending' })).toBeVisible();
  await page.getByRole('button', { name: 'Sort by Album' }).click();
  await page.getByRole('button', { name: 'Album, sorted by Album ascending' }).click();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Album, sorted by Album descending' })).toBeVisible();
  await page.getByRole('button', { name: 'Sort by Duration' }).click();
  await expect(page.getByRole('button', { name: 'Duration, sorted by Duration ascending' })).toBeVisible();
});

test('the date column orders by the time of the action in each list', async ({ page }) => {
  await installTauriFixture(page, {
    platform: 'windows',
    trackCount: 3,
    membershipDates: [
      { dateAdded: 1, favoriteAdded: 3, downloadedAt: 2 },
      { dateAdded: 2, favoriteAdded: 1, downloadedAt: 3 },
      { dateAdded: 3, favoriteAdded: 2, downloadedAt: 1 },
    ],
  });
  const first = page.getByRole('list', { name: 'Track list' }).getByRole('row').first();
  for (const [path, newest, oldest] of [
    ['/collections', '002', '000'],
    ['/favorites', '000', '001'],
    ['/downloads', '001', '002'],
  ]) {
    await page.goto(path);
    await expect(first).toHaveAccessibleName('Play Song 00' + newest);
    await page.getByRole('button', { name: /^Date .* descending$/ }).click();
    await expect(first).toHaveAccessibleName('Play Song 00' + oldest);
  }
});

test('Favorites sorting persists independently of Collections', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', trackCount: 3 });
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Add Song 00001 to favorites' }).click();
  await expect(page.getByRole('button', { name: 'Remove Song 00001 from favorites' })).toBeVisible();
  await page.goto('/favorites');
  await expect(page.getByRole('button', { name: /Date favorited.*descending/ })).toBeVisible();
  await page.getByRole('button', { name: 'Sort by Duration' }).click();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Duration, sorted by Duration ascending' })).toBeVisible();
  await page.goto('/collections');
  await expect(page.getByRole('button', { name: 'Date added, sorted by Date added descending' })).toBeVisible();
});

test('managed cache preferences persist and stay out of Explore', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await installTauriFixture(page);
  await page.goto('/settings/storage');
  await page.locator('#cache summary').click();
  await expect(page.getByLabel('Enable online audio cache')).toBeChecked();
  await expect(page.getByLabel('Cached track limit')).toHaveValue('500');
  await page.getByLabel('Cached track limit').fill('0');
  await page.getByLabel('Enable online audio cache').uncheck();
  await page.reload();
  await page.locator('#cache summary').click();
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
  await page.getByRole('link', { name: 'Storage & Sync' }).click();
  await page.locator('#cache summary').click();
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

test('automatic downloads require confirmation, follow scope changes and persist without duplicates', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 3, holdDownloads: true });
  const calls = (command: string) =>
    page.evaluate((command) => {
      const scope = window as unknown as {
        __calls: { command: string; args: { youtubeId?: string; automaticScope?: string } }[];
      };
      return scope.__calls.filter((call) => call.command === command).map((call) => call.args);
    }, command);
  const finishTransfers = () =>
    page.evaluate(() =>
      (window as unknown as { __finishFixtureDownloads: () => void }).__finishFixtureDownloads(),
    );
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Add Song 00001 to favorites' }).click();
  await expect(page.getByRole('button', { name: 'Remove Song 00001 from favorites' })).toBeVisible();
  await navigate(page, 'Settings');
  await page.getByRole('link', { name: 'General' }).click();
  const dropdown = page.getByRole('button', { name: 'Automatic downloads', exact: true });
  const choose = async (option: string) => {
    await dropdown.click();
    await page.getByRole('option', { name: option, exact: true }).click();
  };
  const dialog = page.getByRole('alertdialog');
  const confirm = () => dialog.getByRole('button', { name: 'Confirm automatic downloads' }).click();
  await expect(dropdown).toHaveText('Off');
  await choose('All Favorites');
  await expect(dialog).toContainText('bandwidth and disk space');
  await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(dropdown).toHaveText('Off');
  expect(await calls('automatic_download_candidates')).toHaveLength(0);

  await choose('All Favorites');
  await confirm();
  await expect.poll(() => calls('download_track')).toMatchObject([
    { youtubeId: '00000000001', automaticScope: 'favorites' },
  ]);
  await finishTransfers();
  await navigate(page, 'Collections');
  await expect(page.getByRole('row', { name: 'Play Song 00001', exact: true })).toBeVisible();
  await expect(page.getByRole('img', { name: 'Available offline' })).toHaveCount(1);

  await navigate(page, 'Settings');
  await page.getByRole('link', { name: 'General' }).click();
  await choose('All Collections');
  await expect(dialog).toContainText('tracks in Collections');
  await confirm();
  await expect.poll(() => calls('download_track')).toMatchObject([
    { youtubeId: '00000000001' },
    { youtubeId: '00000000000', automaticScope: 'collections' },
  ]);
  await choose('All Favorites');
  await expect(dialog).toBeVisible();
  await confirm();
  await finishTransfers();
  await navigate(page, 'Downloads');
  await page.getByRole('tab', { name: 'Download History' }).click();
  const jobs = page.getByRole('list', { name: 'Download jobs' }).getByRole('listitem');
  await expect(jobs).toHaveCount(2);
  await expect(jobs.last()).toContainText('completed');
  expect(await calls('download_track')).toHaveLength(2);

  await navigate(page, 'Settings');
  await page.getByRole('link', { name: 'General' }).click();
  await expect(page).toHaveURL(/\/settings\/general$/);
  await page.reload();
  await expect(dropdown).toHaveText('All Favorites');
  await navigate(page, 'Collections');
  await page.getByRole('button', { name: 'Add Song 00002 to favorites' }).click();
  await expect.poll(() => calls('download_track')).toMatchObject([
    { youtubeId: '00000000002', automaticScope: 'favorites' },
  ]);
  await navigate(page, 'Settings');
  await page.getByRole('link', { name: 'General' }).click();
  await choose('Off');
  await expect(dropdown).toHaveText('Off');
  await finishTransfers();
});

test('clear cache errors use a toast and allow retry without clearing displayed usage', async ({
  page,
}) => {
  await installTauriFixture(page, { cacheTracks: 2, cacheClearFailures: 1 });
  await page.goto('/settings/storage');
  await page.locator('#cache summary').click();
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
  await page.getByRole('link', { name: 'General' }).click();
  const slider = page.getByRole('slider', { name: 'Playback volume', exact: true });
  const footer = page.locator('footer');
  await slider.fill('35');
  await expect(page.getByRole('region', { name: 'Audio preferences' }).locator('output')).toHaveText('35%');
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

test('compact sorting picks a field and reverses it independently', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 700 });
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/collections');
  const selector = page.getByRole('combobox', { name: 'Sort tracks by' });
  await selector.selectOption('artist');
  await page.getByRole('button', { name: /Ascending, switch/ }).click();
  await page.reload();
  await expect(selector).toHaveValue('artist');
  await expect(page.getByRole('button', { name: /Descending, switch/ })).toBeVisible();
});
