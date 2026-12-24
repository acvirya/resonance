import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('flushes the last scroll position on pagehide even before the next scroll event', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1500 });
  await page.goto('/collections');
  await expect(page.getByRole('row').first()).toBeVisible();
  const saved = await page.locator('main').evaluate((main) => {
    main.scrollTop = 12345;
    window.dispatchEvent(new PageTransitionEvent('pagehide'));
    const entries: [string, { scroll: number }][] = JSON.parse(
      sessionStorage.getItem('resonance.navigation.v1') ?? '[]',
    );
    return entries.find(([key]) => key === '/collections')?.[1].scroll;
  });
  expect(saved).toBe(12345);
});

test('wheel input cancels restoration while the catalogue is loading', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 1500, scanDelay: 700 });
  await page.addInitScript(() => {
    sessionStorage.setItem(
      'resonance.navigation.v1',
      JSON.stringify([['/collections', { scroll: 15200 }]]),
    );
  });
  await page.goto('/collections');
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as unknown as { __calls: { command: string }[] }).__calls.some(
          (call) => call.command === 'library_query',
        ),
      ),
    )
    .toBe(true);
  const main = page.locator('main');
  await main.dispatchEvent('wheel', { deltaY: -90 });
  await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeInViewport();
  await expect.poll(() => main.evaluate((node) => node.scrollTop)).toBe(0);
});

test('reload retains the saved destination while its catalogue range is still pending', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 1500, scanDelay: 700 });
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('resonance.navigation.v1'))
      sessionStorage.setItem(
        'resonance.navigation.v1',
        JSON.stringify([['/collections', { scroll: 40800 }]]),
      );
  });
  await page.goto('/collections');
  await expect(page.getByText('Loading collections…', { exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('row', { name: 'Play Song 00639', exact: true })).toBeInViewport({
    timeout: 6000,
  });
});

test('restores collection query and virtual scroll after navigation and Back', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 1500 });
  await page.goto('/collections');
  const firstTrack = page.getByRole('row', { name: 'Play Song 00000', exact: true });
  const scroller = page.locator('main');
  await expect(firstTrack).toBeVisible();
  await scroller.evaluate((main) => {
    main.scrollTop = 300;
  });
  await expect.poll(() => scroller.evaluate((main) => main.scrollTop)).toBe(300);
  await page.getByRole('searchbox', { name: 'Search tracks', exact: true }).fill('Song');
  await expect.poll(() => scroller.evaluate((main) => main.scrollTop)).toBe(0);
  await expect(firstTrack).toBeInViewport();
  await page.locator('main').evaluate((main) => {
    main.scrollTop = 40800;
  });
  await expect.poll(() => page.locator('main').evaluate((m) => m.scrollTop)).toBe(40800);
  await page
    .getByRole('navigation', { name: 'Main navigation', exact: true })
    .getByRole('link', { name: 'Home', exact: true })
    .click();
  await expect(page).toHaveURL(/\/$/);
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/\/collections$/);
  await expect(page.getByRole('searchbox', { name: 'Search tracks', exact: true })).toHaveValue(
    'Song',
  );
  await expect.poll(() => page.locator('main').evaluate((m) => m.scrollTop)).toBe(40800);
  await expect(page.getByRole('row', { name: 'Play Song 00639', exact: true })).toBeInViewport();
  await page.reload();
  await expect(page.getByRole('searchbox', { name: 'Search tracks', exact: true })).toHaveValue(
    'Song',
  );
  await expect.poll(() => page.locator('main').evaluate((m) => m.scrollTop)).toBe(40800);
  const offsets = await page.evaluate(() =>
    (
      window as unknown as { __calls: { command: string; args: { query: { offset: number } } }[] }
    ).__calls
      .filter((call) => call.command === 'library_query')
      .map((call) => call.args.query.offset),
  );
  expect(offsets).toContain(600);
  expect(offsets).not.toContain(0);
});

for (const width of [375, 1024]) {
  test(`playlist detail and Explore keep independent search and scroll through Back at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 720 });
    await installTauriFixture(page, { remoteCount: 30 });
    await page.addInitScript(() => {
      if (localStorage.getItem('resonance.v1.playlists')) return;
      localStorage.setItem(
        'resonance.v1.playlists',
        JSON.stringify(
          Array.from({ length: 100 }, (_, i) => ({
            id: `mix-${i}`,
            name: `Mix ${String(i).padStart(3, '0')}`,
            tracks: Array.from({ length: 20 }, (_, j) => ({
              id: `youtube:playlist${String(j).padStart(3, '0')}`,
              youtubeId: `playlist${String(j).padStart(3, '0')}`,
              source: 'youtube',
              title: `Playlist Song ${j}`,
              duration: 30,
            })),
          })),
        ),
      );
    });
    await page.goto('/playlists');
    await page.getByRole('searchbox', { name: 'Search playlists' }).fill('Mix 0');
    const destination = page.getByRole('link', { name: 'Open Mix 020', exact: true });
    await destination.scrollIntoViewIfNeeded();
    const listScroll = await page.locator('main').evaluate((main) => main.scrollTop);
    expect(listScroll).toBeGreaterThan(0);
    await expect(page.getByRole('searchbox', { name: 'Search playlists' })).toBeInViewport({
      ratio: 1,
    });
    await destination.click();
    await expect(page.getByRole('heading', { name: 'Mix 020', exact: true })).toBeVisible();
    await expect(
      page.getByRole('row', { name: 'Play Playlist Song 0', exact: true }),
    ).toBeVisible();
    await page.locator('main').evaluate((main) => {
      main.scrollTop = 420;
    });
    await expect.poll(() => page.locator('main').evaluate((main) => main.scrollTop)).toBe(420);
    await expect(page.getByRole('heading', { name: 'Mix 020', exact: true })).toBeInViewport({
      ratio: 1,
    });
    await expect(page.getByRole('group', { name: 'Track columns' })).toBeInViewport({ ratio: 1 });
    await page.getByRole('link', { name: 'Explore', exact: true }).first().click();
    await page.getByRole('searchbox', { name: 'Search online' }).fill('Different artist');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeVisible();
    await page.goBack();
    await expect(page.getByRole('heading', { name: 'Mix 020', exact: true })).toBeVisible();
    await expect.poll(() => page.locator('main').evaluate((main) => main.scrollTop)).toBe(420);
    await page.goBack();
    await expect(page.getByRole('searchbox', { name: 'Search playlists' })).toHaveValue('Mix 0');
    await expect
      .poll(() => page.locator('main').evaluate((main) => main.scrollTop))
      .toBe(listScroll);
    await page.getByRole('link', { name: 'Explore', exact: true }).first().click();
    await expect(page.getByRole('searchbox', { name: 'Search online' })).toHaveValue(
      'Different artist',
    );
    await expect(page.getByRole('row', { name: 'Play Song 00000', exact: true })).toBeVisible();
  });
}
