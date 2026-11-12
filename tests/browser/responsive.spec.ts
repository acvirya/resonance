import { expect, test, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { switchPlayerMode } from './player-mode';

test.use({ reducedMotion: 'reduce' });

async function navigate(page: Page, name: string) {
  const menu = page.getByRole('button', { name: 'Open navigation', exact: true });
  if (await menu.isVisible()) await menu.click();
  await page.getByRole('link', { name, exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Navigation', exact: true })).toHaveCount(0);
  const current = page.locator('nav').getByRole('link', { name, exact: true, includeHidden: true });
  await expect(current).toHaveAttribute('aria-current', 'page');
}

async function fitsViewport(page: Page) {
  const overflow = await page.evaluate(() => {
    const width = window.innerWidth;
    return [...document.querySelectorAll<HTMLElement>('body *')]
      .filter((element) => {
        if (!element.getClientRects().length) return false;
        const rect = element.getBoundingClientRect();
        return rect.width > 0 && (rect.left < -1 || rect.right > width + 1);
      })
      .slice(0, 8)
      .map((element) => `${element.tagName}.${element.className}`);
  });
  expect(overflow, 'All rendered components must stay within the viewport').toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
    page.viewportSize()!.width + 1,
  );
}

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`all tabs and interactive overlays fit ${width}px`, async ({ page }, testInfo) => {
    const errors: string[] = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.setViewportSize({ width, height: width <= 375 ? 667 : width === 1920 ? 1080 : 800 });
    await installTauriFixture(page);
    await page.addInitScript(() => {
      localStorage.setItem(
        'resonance.v1.playlists',
        JSON.stringify([
          {
            id: 'responsive',
            name: 'A very long playlist name for testing small screens and desktop layouts',
            tracks: Array.from({ length: 50 }, (_, i) => ({
              id: `youtube:${String(i + 7000).padStart(11, '0')}`,
              youtubeId: String(i + 7000).padStart(11, '0'),
              title: `A very long song title that should truncate gracefully ${i}`,
              artist: 'An artist with a long display name',
              album: 'An album with a long name',
              duration: 30,
              source: 'youtube',
              filePath: `/music/responsive-${i}.wav`,
            })),
          },
        ]),
      );
    });
    await page.goto('/');
    const titleBar = page.getByRole('banner', { name: 'Title bar', exact: true });
    for (const name of ['Resonance menu', 'Minimize', 'Maximize', 'Close']) {
      const control = titleBar.getByRole('button', { name, exact: true });
      await expect(control).toBeInViewport();
      expect((await control.boundingBox())!.width).toBeGreaterThanOrEqual(44);
    }
    await expect(page.getByRole('button', { name: 'Hide to tray', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Stop', exact: true })).toHaveCount(0);
    // Migrated playlist tracks now join Library and sort before this fixture.
    await page.getByLabel('Search tracks').fill('YouTube');
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('button', { name: 'Scan Folder' })).toHaveCount(0);
    await page.getByLabel('Search tracks').fill('YouTube');
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
    await page.getByLabel('Clear search').click();
    await expect(page.getByLabel('Search tracks')).toBeFocused();
    await page.getByLabel('Search tracks').fill('YouTube');
    await page
      .getByRole('button', { name: 'Add YouTube Fixture to favorites', exact: true })
      .click();
    const actions = page.getByRole('button', { name: 'Actions for YouTube Fixture', exact: true });
    await actions.focus();
    await page.keyboard.press('Enter');
    await page.getByRole('menuitem', { name: 'Edit Metadata' }).click();
    const editor = page.getByRole('dialog', { name: 'Edit Metadata' });
    await expect(editor).toBeVisible();
    await fitsViewport(page);
    await page.getByRole('button', { name: 'Cancel', exact: true }).scrollIntoViewIfNeeded();
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeInViewport();
    await page.keyboard.press('Escape');
    await expect(editor).not.toBeVisible();
    await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
    await expect(
      page.locator('main').getByRole('img', { name: 'In Library', exact: true }),
    ).toBeInViewport();
    await expect(
      page.locator('footer').getByRole('img', { name: 'In Library', exact: true }),
    ).toBeInViewport();
    if (width < 768) {
      if (width < 768) await expect(page.getByLabel('Volume', { exact: true })).toBeHidden();
      await page.getByRole('button', { name: 'Open full player', exact: true }).click();
      await expect(page.getByRole('dialog', { name: 'Now playing', exact: true })).toBeVisible();
    }
    for (const name of [
      'Previous',
      'Pause',
      'Next',
      'Shuffle off',
      'Repeat off',
      'Mute',
      'Toggle Queue',
    ]) {
      const control = page.locator('footer').getByRole('button', { name, exact: true });
      await control.scrollIntoViewIfNeeded();
      await expect(control).toBeInViewport();
      const bounds = await control.boundingBox();
      expect(bounds!.width).toBeGreaterThanOrEqual(44);
      expect(bounds!.height).toBeGreaterThanOrEqual(44);
    }
    await expect(page.getByLabel('Volume', { exact: true })).toBeInViewport();
    await fitsViewport(page);
    if (width < 768) {
      await page.keyboard.press('Escape');
      await expect(page.getByRole('dialog', { name: 'Now playing', exact: true })).toHaveCount(0);
    }
    await testInfo.attach(`library-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`library-${width}.png`) }),
      contentType: 'image/png',
    });

    await navigate(page, 'Favorites');
    await page.getByLabel('Cari favorit').fill('YouTube');
    await expect(page.getByRole('row').first()).toBeVisible();
    await fitsViewport(page);
    await testInfo.attach(`favorites-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`favorites-${width}.png`) }),
      contentType: 'image/png',
    });

    await navigate(page, 'Explore');
    await expect(page.getByRole('checkbox')).toHaveCount(0);
    await page.getByLabel('Search online').fill('fixture');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
    const track = page.getByRole('listitem').filter({
      has: page.getByRole('row', { name: 'Play Online Fixture', exact: true }),
    });
    await expect(track.getByRole('button')).toHaveCount(2);
    await track.scrollIntoViewIfNeeded();
    await expect(
      track.getByRole('button', { name: 'Add Online Fixture to favorites', exact: true }),
    ).toBeInViewport();
    await track.getByRole('button', { name: 'Actions for Online Fixture' }).click();
    await fitsViewport(page);
    await page.getByRole('menuitem', { name: 'Download Online Fixture', exact: true }).click();
    await expect(page.getByLabel('Downloads', { exact: true })).toContainText('completed');
    await expect(
      track.getByRole('img', { name: 'Available offline', exact: true }),
    ).toBeInViewport();
    await fitsViewport(page);
    await testInfo.attach(`explore-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`explore-${width}.png`) }),
      contentType: 'image/png',
    });

    await navigate(page, 'Playlists');
    await page.getByRole('link', { name: /^Open A very long playlist/ }).click();
    await page.getByRole('button', { name: 'Play all', exact: true }).click();
    expect((await page.locator('footer .player-title').boundingBox())!.width).toBeGreaterThan(48);
    await fitsViewport(page);
    if (width < 768)
      await page.getByRole('button', { name: 'Open full player', exact: true }).click();
    await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
    const queued = page.getByRole('list', { name: 'Playing queue', exact: true });
    await expect(queued).toBeVisible();
    await page.mouse.move(0, 0);
    const scrollbar = await queued.evaluate((element) => ({
      color: getComputedStyle(element, '::-webkit-scrollbar-thumb').backgroundColor,
      radius: getComputedStyle(element, '::-webkit-scrollbar-thumb').borderRadius,
      scrollable: element.scrollHeight > element.clientHeight,
    }));
    expect(scrollbar).toEqual({ color: 'rgb(82, 82, 91)', radius: '999px', scrollable: true });
    await fitsViewport(page);
    expect(await queued.getByRole('listitem').count()).toBeLessThan(30);
    await testInfo.attach(`queue-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`queue-${width}.png`) }),
      contentType: 'image/png',
    });
    await page.keyboard.press('Escape');
    await fitsViewport(page);
    await testInfo.attach(`playlists-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`playlists-${width}.png`) }),
      contentType: 'image/png',
    });

    await navigate(page, 'Recent');
    await expect(page.getByRole('heading', { name: 'Recent Tracks' })).toBeVisible();
    await fitsViewport(page);
    await testInfo.attach(`recent-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`recent-${width}.png`) }),
      contentType: 'image/png',
    });

    await navigate(page, 'Settings');
    await page.getByRole('button', { name: 'Check online tools' }).click();
    await expect(page.getByText('FFmpeg missing', { exact: false })).toBeVisible();
    await fitsViewport(page);
    await page.getByRole('heading', { name: 'About Resonance' }).scrollIntoViewIfNeeded();
    await expect(page.getByRole('heading', { name: 'About Resonance' })).toBeInViewport();
    await testInfo.attach(`settings-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`settings-${width}.png`) }),
      contentType: 'image/png',
    });
    expect(errors).toEqual([]);
  });
}

test('navigation dialog traps focus, closes on Escape and restores its trigger', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 480 });
  await installTauriFixture(page);
  await page.goto('/');
  const trigger = page.getByRole('button', { name: 'Open navigation' });
  await trigger.click();
  const close = page.getByRole('link', { name: 'Explore', exact: true });
  await expect(close).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(page.getByRole('button', { name: 'Close navigation', exact: true })).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(page.getByRole('link', { name: 'Pinned Playlists' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Close navigation', exact: true })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(close).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(trigger).toBeFocused();
  await fitsViewport(page);
});

test('minimum full and mini player sizes retain all playback controls', async ({ page }) => {
  const error = 'Audio device unavailable. '.repeat(30);
  await installTauriFixture(page, { playbackError: error });
  await page.setViewportSize({ width: 320, height: 480 });
  await page.goto('/');
  await expect(page.getByRole('row', { name: 'Play YouTube Fixture', exact: true })).toBeVisible();
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('Audio device unavailable');
  await page.getByRole('button', { name: 'Dismiss notification' }).click();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await switchPlayerMode(page, 'Mini player');
  await page.setViewportSize({ width: 320, height: 260 });
  await expect(page.locator('main')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Resonance menu', exact: true })).toBeInViewport();
  await expect(page.getByRole('button', { name: 'Toggle Queue', exact: true })).toBeInViewport();
  const footer = await page.locator('footer').boundingBox();
  expect(footer!.y + footer!.height).toBeLessThanOrEqual(260);
  await fitsViewport(page);
  await switchPlayerMode(page, 'Full player');
  await page.setViewportSize({ width: 320, height: 480 });
  await expect(page.getByRole('heading', { name: 'All Tracks' })).toBeVisible();
  await fitsViewport(page);
});

test('mini player queue action opens the full player and a dismissible queue', async ({ page }) => {
  await installTauriFixture(page);
  await page.setViewportSize({ width: 520, height: 480 });
  await page.goto('/');
  await switchPlayerMode(page, 'Mini player');
  await page.setViewportSize({ width: 520, height: 280 });
  await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  await page.setViewportSize({ width: 520, height: 480 });
  await expect(page.getByRole('button', { name: 'Resonance menu', exact: true })).toBeVisible();
  await expect(page.getByRole('dialog', { name: 'Playing tracks', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Playing tracks', exact: true })).toHaveCount(0);
  await fitsViewport(page);
});
