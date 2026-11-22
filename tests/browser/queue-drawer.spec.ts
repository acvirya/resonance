import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { swipe } from './swipe';

test.use({ hasTouch: true, reducedMotion: 'reduce' });

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`queue uses a dismissible ${width < 768 ? 'bottom sheet' : 'side drawer'} below the title bar at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: width === 320 ? 480 : 800 });
    await installTauriFixture(page, { radioPages: [['Radio suggestion']] });
    await page.goto('/collections');
    await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
    if (width < 768) await page.getByRole('button', { name: 'Open full player' }).click();
    await page.getByRole('button', { name: 'Toggle Queue' }).click();
    const dialog = page.getByRole('dialog', { name: 'Playing tracks', exact: true });
    await expect(page.getByRole('searchbox', { name: 'Search queue' })).toBeFocused();
    await expect(dialog.getByRole('button', { name: 'Play Radio suggestion from Up Next' }))
      .toBeInViewport();
    await expect(page.getByRole('button', { name: 'Close Queue', exact: true })).toHaveCount(0);
    const trash = dialog.getByRole('button', { name: 'Clear Queue' });
    await expect(trash).toHaveText('');
    const indicator = dialog.getByRole('button', { name: 'Close playing tracks' });
    await expect(indicator).toBeVisible({ visible: width < 768 });
    // Wait for the entrance transition to settle before checking exact geometry.
    await expect
      .poll(async () =>
        Math.round((await dialog.boundingBox())!.y + (await dialog.boundingBox())!.height),
      )
      .toBe(page.viewportSize()!.height);
    const bounds = (await dialog.boundingBox())!;
    expect(bounds.y).toBeGreaterThanOrEqual(44);
    if (width < 768) {
      expect(bounds.x).toBe(0);
      expect(bounds.width).toBe(width);
      expect(bounds.y).toBeGreaterThan(68);
    } else {
      expect(bounds.y).toBe(44);
      expect(bounds.width).toBeCloseTo(384, 2);
      expect(bounds.x).toBeCloseTo(width - 384, 2);
    }
    expect((await page.locator('.drawer-layer').boundingBox())!.y).toBe(44);
    if (width < 768) {
      await expect(page.locator('footer.expanded')).toHaveCount(1);
      await expect(page.locator('footer').locator('..')).toHaveAttribute('inert', '');
    } else
      expect(
        await page.getByRole('banner', { name: 'Title bar' }).evaluate((element) => {
          const rect = element.getBoundingClientRect();
          return element.contains(document.elementFromPoint(rect.right - 22, rect.top + 22));
        }),
      ).toBe(true);
    await testInfo.attach(`drawer-${width}`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    });
    await page
      .getByRole('button', { name: 'Dismiss playing tracks' })
      .click({ position: { x: 5, y: 5 } });
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Toggle Queue', exact: true })).toBeFocused();
    if (width < 768) await expect(page.getByRole('dialog', { name: 'Now playing' })).toBeVisible();
  });
}

test('prebuffers and promotes Up Next tracks, then refills without duplicating the queue', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  await installTauriFixture(page, {
    radioPages: [
      ['Radio A', 'Radio B', 'Radio C'],
      ['Radio B', 'Radio D', 'Radio E'],
    ],
  });
  await page.addInitScript(() => {
    const original = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function (this: HTMLMediaElement) {
      Object.assign(window, { __radioAudio: this });
      return original.call(this);
    };
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Pause YouTube Fixture', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const drawer = page.getByRole('dialog', { name: 'Playing tracks' });
  const playing = drawer.getByRole('list', { name: 'Playing queue' });
  const upNext = drawer.getByRole('list', { name: 'Up Next' });
  const suggested = (name: string) =>
    upNext.getByRole('button', { name: `Play ${name} from Up Next`, exact: true });
  const active = (name: string) =>
    playing.getByRole('button', { name: `Play ${name}`, exact: true });
  const calls = () => page.evaluate(() => (window as unknown as {
    __calls: { command: string; args: Record<string, unknown> }[];
  }).__calls);
  await expect(playing.getByRole('listitem')).toHaveCount(1);
  await expect(upNext.getByRole('listitem')).toHaveCount(3);
  await page.evaluate(() => {
    const audio = (window as unknown as { __radioAudio: HTMLAudioElement }).__radioAudio;
    audio.currentTime = 15;
    audio.dispatchEvent(new Event('timeupdate'));
  });
  await expect.poll(calls).toContainEqual({
    command: 'prepare_stream',
    args: { preparationId: expect.any(String), youtubeId: 'radio000000' },
  });
  await page.evaluate(() => {
    const audio = (window as unknown as { __radioAudio: HTMLAudioElement }).__radioAudio;
    audio.dispatchEvent(new Event('ended'));
  });
  await expect(active('Radio A')).toHaveAttribute('data-current', 'true');
  await expect(suggested('Radio A')).toHaveCount(0);
  await expect(suggested('Radio D')).toBeVisible();
  await expect(suggested('Radio B')).toHaveCount(1);
  expect(await calls()).toContainEqual({
    command: 'online_radio',
    args: { youtubeId: 'fixture0001', continuation: '1' },
  });
  expect(await calls()).toContainEqual({
    command: 'consume_prepared_stream',
    args: { preparationId: expect.any(String) },
  });
  await suggested('Radio D').press('Enter');
  await expect(active('Radio D')).toHaveAttribute('data-current', 'true');
  await expect(playing.getByRole('listitem').last()).toContainText('Radio D');
  await expect(suggested('Radio D')).toHaveCount(0);
  await expect(suggested('Radio C')).toBeVisible();
  await drawer.getByRole('button', { name: 'Clear Queue' }).click();
  await expect(drawer.getByRole('heading', { name: 'Up Next' })).toHaveCount(0);
});

test('queue search retains original indices for removal and playback in a large queue', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await installTauriFixture(page);
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 5000 }, (_, i) => ({
      id: `youtube:${String(i + 20000).padStart(11, '0')}`,
      youtubeId: String(i + 20000).padStart(11, '0'),
      title: `Queue song ${String(i).padStart(4, '0')}`,
      artist: i >= 4998 ? 'Needle singer' : 'Other',
      duration: 30,
      source: 'youtube',
    }));
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([{ id: 'search-queue', name: 'Search queue', tracks }]),
    );
  });
  await page.goto('/playlists/search-queue');
  await expect(page.getByRole('row', { name: 'Play Queue song 0000', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Play all', exact: true }).click();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const dialog = page.getByRole('dialog', { name: 'Playing tracks' });
  const search = dialog.getByRole('searchbox', { name: 'Search queue' });
  await search.fill('no results');
  await expect(dialog.getByText('No matching tracks.')).toBeVisible();
  await search.fill('Needle');
  await expect(dialog.getByRole('status')).toHaveText('2 of 5000 tracks');
  const list = dialog.getByRole('list', { name: 'Playing queue' });
  await expect(list.getByRole('listitem')).toHaveCount(2);
  await dialog
    .getByRole('button', { name: 'Remove Queue song 4998 from queue', exact: true })
    .click();
  await expect(dialog.getByRole('status')).toHaveText('1 of 4999 tracks');
  const last = list.getByRole('button', { name: 'Play Queue song 4999', exact: true });
  await last.click();
  await expect(last).toHaveAttribute('data-current', 'true');
  await search.fill('');
  await expect(list.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '4999');
  expect(await list.getByRole('listitem').count()).toBeLessThan(30);
  await dialog.getByRole('button', { name: 'Clear Queue' }).click();
  await expect(dialog.getByText(/The queue is empty/)).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Clear Queue' })).toBeDisabled();
});

test('mobile queue drag indicator dismisses its bottom sheet', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await page.getByRole('button', { name: 'Open full player' }).click();
  await page.getByRole('button', { name: 'Toggle Queue' }).click();
  const dialog = page.getByRole('dialog', { name: 'Playing tracks' });
  const indicator = dialog.getByRole('button', { name: 'Close playing tracks' });
  await swipe(page, indicator, 60, 10);
  await expect(dialog).toBeVisible();
  await swipe(page, indicator, 0, 120, true);
  await expect(dialog).toBeVisible();
  await swipe(page, indicator, 0, 120);
  await expect(dialog).toHaveCount(0);
  const player = page.getByRole('dialog', { name: 'Now playing' });
  await expect(player).toBeVisible();
  await expect(player.getByRole('button', { name: 'Toggle Queue' })).toBeFocused();
  await expect(player.getByRole('heading', { name: 'YouTube Fixture' })).toBeVisible();
});
