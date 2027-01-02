import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('a previously enabled offline filter no longer hides streaming tracks in Library views', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await expect(page.getByRole('row', { name: 'Play YouTube Fixture', exact: true })).toBeVisible();
  await page.evaluate(() => {
    const track = {
      id: 'youtube:fixture0001',
      youtubeId: 'fixture0001',
      title: 'YouTube Fixture',
      source: 'youtube',
      duration: 30,
      inLibrary: true,
      isFavorite: true,
      recent: Date.now(),
      downloaded: false,
    };
    localStorage.setItem(
      '__native_fixture',
      JSON.stringify({
        migrated: true,
        records: { [track.id]: track },
        playlists: [{ id: 'mix', name: 'Streaming mix', tracks: [track] }],
      }),
    );
  });
  await page.addInitScript(() => {
    sessionStorage.setItem(
      'resonance.navigation.v1',
      JSON.stringify(
        ['collection:favorites', '/recent', '/playlists/mix'].map((key) => [
          key,
          { offlineOnly: true },
        ]),
      ),
    );
  });
  for (const route of ['/recent', '/favorites', '/playlists/mix']) {
    await page.goto(route);
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('button', { name: 'Available offline', exact: true })).toHaveCount(
      0,
    );
  }
  await page.goto('/downloads');
  await expect(page.getByText('No tracks available offline', { exact: true })).toBeVisible();
  await expect(page.getByRole('list', { name: 'Track list' })).toHaveCount(0);
});

test('Recents includes older plays beyond the first hundred, newest first', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', trackCount: 152 });
  await page.goto('/collections');
  await page.getByRole('list', { name: 'Track list' }).waitFor();
  await page.evaluate(() => {
    const records = Object.fromEntries(Array.from({ length: 151 }, (_, index) => [
      'youtube:' + String(index).padStart(11, '0'), {
        id: 'youtube:' + String(index).padStart(11, '0'),
        youtubeId: String(index).padStart(11, '0'),
        title: 'Song ' + String(index).padStart(5, '0'),
        duration: 30,
        source: 'youtube',
        inLibrary: true,
        recent: index + 1,
      },
    ]));
    localStorage.setItem('__native_fixture', JSON.stringify({ migrated: true, records, playlists: [] }));
  });
  await page.goto('/recent');
  const list = page.getByRole('list', { name: 'Track list' });
  await expect(list.getByRole('row').first()).toHaveAccessibleName('Play Song 00150');
  await page.getByLabel('Search recents').fill('Song 00000');
  await expect(list.getByRole('row')).toHaveCount(1);
  await expect(list).toContainText('Song 00000');
});

test('Downloaded replaces the Collections offline filter and queue skips unavailable tracks', async ({
  page,
  context,
}) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/collections');
  await expect(page.getByRole('button', { name: 'Available offline' })).toHaveCount(0);
  await page.goto('/downloads');
  await expect(page.getByRole('tab', { name: 'Downloaded', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(0);
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Actions for Song 00000', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download Song 00000', exact: true }).click();
  await expect(page.getByRole('img', { name: 'Available offline' })).toBeVisible();
  await page.goto('/downloads');
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(1);
  await page.goto('/collections');
  await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(3);
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  // Keep fixture HTTP audio reachable while reporting the platform's offline event.
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => false });
    window.dispatchEvent(new Event('offline'));
  });
  const before = await page.evaluate(
    () => (window as any).__calls.filter((call: any) => call.command === 'online_metadata').length,
  );
  await page.locator('footer').getByRole('button', { name: 'Next', exact: true }).click();
  await expect(page.getByText('Offline mode skipped tracks without saved audio.')).toBeVisible();
  await expect(page.locator('footer').getByRole('button', { name: 'Play', exact: true })).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).__calls
          .filter((call: any) => call.command === 'available_audio_ids')
          .map((call: any) => call.args.ids.length),
      ),
    )
    .toEqual([1, 2]);
  expect(
    await page.evaluate(
      () =>
        (window as any).__calls.filter((call: any) => call.command === 'online_metadata').length,
    ),
  ).toBe(before);
  await context.setOffline(false);
});
