import { expect, test } from '@playwright/test';
import { swipe } from './swipe';
import { installTauriFixture } from './tauri';
import { expectTitleBadge } from './title-badge';

test.use({ reducedMotion: 'reduce', hasTouch: true });

test('seekbar fill meets the thumb at a fractional playback position', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 900 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const footer = page.locator('footer');
  await footer.getByRole('button', { name: 'Pause', exact: true }).click();
  const progress = footer.getByRole('slider', { name: 'Track progress' });
  await progress.fill('24.4');
  expect(await progress.inputValue()).toBe('24.4');

  // At the rail's centerline, emerald should stop at the left edge of the white thumb.
  const image = await progress.screenshot({ scale: 'css' });
  const { thumbCenter, fillEnd } = await page.evaluate(async (png) => {
    const bitmap = await createImageBitmap(
      new Blob([Uint8Array.from(atob(png), (byte) => byte.charCodeAt(0))], { type: 'image/png' }),
    );
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const ctx = canvas.getContext('2d')!;
    ctx.drawImage(bitmap, 0, 0);
    const center = Math.floor(bitmap.height / 2);
    const { data } = ctx.getImageData(0, center, bitmap.width, 1);
    let left = -1;
    let right = -1;
    let fillEnd = -1;
    for (let x = 0; x < bitmap.width; x++) {
      const [r, g, b] = data.subarray(x * 4, x * 4 + 3);
      if (r > 240 && g > 240 && b > 240) {
        if (left < 0) left = x;
        right = x;
      }
      if (g > 170 && r < 80) fillEnd = x;
    }
    return { thumbCenter: (left + right) / 2, fillEnd };
  }, image.toString('base64'));
  expect(thumbCenter).toBeGreaterThan(0);
  expect(thumbCenter - fillEnd).toBeGreaterThanOrEqual(4);
  expect(thumbCenter - fillEnd).toBeLessThanOrEqual(8);

  await footer.getByRole('button', { name: 'Play', exact: true }).click();
  await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThan(24.4);
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`player layout and navigation fit ${width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: width === 320 ? 480 : width < 768 ? 800 : 900 });
    await installTauriFixture(page);
    await page.goto('/collections');
    const footer = page.locator('footer');
    if (width < 768)
      await expect(footer.getByRole('button', { name: 'Open full player' })).toBeDisabled();
    await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
    await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    await expectTitleBadge(footer.getByRole('img', { name: 'In Collections', exact: true }));
    await testInfo.attach(`player-bar-${width}`, {
      body: await footer.screenshot({ path: testInfo.outputPath(`player-bar-${width}.png`) }),
      contentType: 'image/png',
    });
    if (width >= 768) {
      await expect(footer.getByRole('button', { name: 'Open full player' })).toHaveCount(0);
      await expect(footer.getByLabel('Volume', { exact: true })).toBeInViewport();
      expect(
        (await footer.getByLabel('Volume', { exact: true }).boundingBox())!.width,
      ).toBeLessThanOrEqual(128);
      await expect(footer.getByRole('button', { name: 'Previous', exact: true })).toBeInViewport();
      for (const name of ['Next', 'Shuffle off', 'Repeat off', 'Toggle Queue', 'Track actions'])
        await expect(footer.getByRole('button', { name, exact: true })).toBeInViewport();
      await expect(footer.getByLabel('Track progress', { exact: true })).toBeInViewport();
      expect((await footer.boundingBox())!.height).toBeLessThanOrEqual(90);
      const controls = (await footer.locator('.player-controls').boundingBox())!;
      expect(Math.abs(controls.x + controls.width / 2 - width / 2)).toBeLessThan(1);
      const actions = footer.getByRole('button', { name: 'Track actions', exact: true });
      const queueBounds = (await footer
        .getByRole('button', { name: 'Toggle Queue' })
        .boundingBox())!;
      const actionBounds = (await actions.boundingBox())!;
      expect(actionBounds.x).toBeGreaterThanOrEqual(queueBounds.x + queueBounds.width);
      expect(actionBounds.y).toBe(queueBounds.y);
      expect(actionBounds.width).toBeGreaterThanOrEqual(44);
      await actions.focus();
      await page.keyboard.press('Enter');
      await expect(
        page.getByRole('menuitem', { name: 'Track details', exact: true }),
      ).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(page.getByRole('menu')).toHaveCount(0);
      await expect(actions).toBeFocused();
      await expect(footer.getByRole('button', { name: 'Play', exact: true })).toBeVisible();
      return;
    }
    if (width < 768) {
      expect((await footer.boundingBox())!.height).toBeLessThanOrEqual(68);
      await expect(
        footer.getByRole('img', { name: 'In Collections', exact: true }),
      ).toBeInViewport();
      await expect(
        footer.getByRole('button', { name: 'Add to favorites', exact: true }),
      ).toBeVisible({ visible: width >= 375 });
      for (const label of ['Volume', 'Track progress'])
        await expect(footer.getByLabel(label, { exact: true })).toBeHidden();
      for (const name of ['Next', 'Previous', 'Toggle Queue', 'Track actions'])
        await expect(footer.getByRole('button', { name, exact: true })).toBeHidden();
    }
    const url = page.url();
    await footer.getByRole('button', { name: 'Open full player', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Now playing', exact: true });
    const close = dialog.getByRole('button', { name: 'Close full player', exact: true });
    await expect(close).toBeFocused();
    await expect(page.locator('main').locator('..')).toHaveAttribute('inert', '');
    await page.keyboard.press('Shift+Tab');
    await expect(dialog.getByRole('button', { name: 'Repeat off' })).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(close).toBeFocused();
    for (const name of [
      'Previous',
      'Play',
      'Next',
      'Shuffle off',
      'Repeat off',
      'Toggle Queue',
      'Add to favorites',
    ]) {
      const control = dialog.getByRole('button', { name, exact: true });
      await control.scrollIntoViewIfNeeded();
      await expect(control).toBeInViewport();
      const bounds = (await control.boundingBox())!;
      expect(bounds.width).toBeGreaterThanOrEqual(44);
      expect(bounds.height).toBeGreaterThanOrEqual(44);
    }
    await expect(dialog.getByLabel('Volume', { exact: true })).toHaveCount(0);
    await expect(dialog.getByRole('button', { name: 'Mute', exact: true })).toHaveCount(0);
    for (const label of ['Track progress']) {
      await dialog.getByLabel(label, { exact: true }).scrollIntoViewIfNeeded();
      await expect(dialog.getByLabel(label, { exact: true })).toBeInViewport();
    }
    await dialog.evaluate((element) => {
      element.scrollTop = 0;
    });
    expect((await dialog.locator('.player-heading').boundingBox())!.y).toBeLessThan(65);
    const title = (await dialog.locator('.player-title').boundingBox())!;
    const seek = (await dialog.locator('.player-progress').boundingBox())!;
    const playback = (await dialog.locator('.player-controls').boundingBox())!;
    const favorite = (await dialog
      .getByRole('button', { name: 'Add to favorites', exact: true })
      .boundingBox())!;
    const queue = (await dialog
      .getByRole('button', { name: 'Toggle Queue', exact: true })
      .boundingBox())!;
    expect(queue.x).toBeGreaterThanOrEqual(favorite.x + favorite.width);
    expect(queue.y).toBe(favorite.y);
    expect(queue.x + queue.width).toBeLessThanOrEqual(width - 20);
    await expect(dialog.locator('.player-options')).toHaveCount(0);
    expect(title.y + title.height).toBeLessThanOrEqual(seek.y);
    expect(seek.y + seek.height).toBeLessThanOrEqual(playback.y);
    if (width === 320)
      expect(await dialog.evaluate((element) => element.scrollHeight > element.clientHeight)).toBe(
        true,
      );
    await testInfo.attach(`expanded-player-${width}`, {
      body: await page.screenshot({ path: testInfo.outputPath(`expanded-player-${width}.png`) }),
      contentType: 'image/png',
    });
    const progress = dialog.getByLabel('Track progress', { exact: true });
    await progress.press('Home');
    // Seek commands briefly disable controls while the queue commits the operation.
    await expect(progress).toBeEnabled();
    await progress.press('ArrowRight');
    await expect(progress).toHaveValue('1');
    await page.evaluate(() => history.back());
    await expect(dialog).toHaveCount(0);
    await expect(page).toHaveURL(url);
    await expect(footer.getByRole('button', { name: 'Open full player' })).toBeFocused();
    await expect(page.locator('main').locator('..')).not.toHaveAttribute('inert');
    await page.evaluate(() => history.forward());
    await expect(dialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(page).toHaveURL(url);
    await footer.getByRole('button', { name: 'Open full player' }).click();
    await dialog.getByRole('button', { name: 'Toggle Queue' }).click();
    // The player stays mounted beneath the queue and is temporarily inert.
    await expect(footer).toHaveClass(/expanded/);
    await expect(footer.locator('..')).toHaveAttribute('inert', '');
    await expect(page.getByRole('searchbox', { name: 'Search queue' })).not.toBeFocused();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'Playing tracks' })).toHaveCount(0);
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Toggle Queue' })).toBeFocused();
    await expect(progress).toHaveValue('1');
    // Opening the queue must also preserve the player's shallow history entry.
    await page.evaluate(() => history.back());
    await expect(dialog).toHaveCount(0);
    await page.evaluate(() => history.forward());
    await expect(dialog).toBeVisible();
    await page.setViewportSize({ width: 768, height: 800 });
    await expect(dialog).toHaveCount(0);
    await expect(footer.getByLabel('Volume', { exact: true })).toBeInViewport();
    await expect(page).toHaveURL(url);
  });
}

test('touch swipes open and close the player without hijacking controls or changing playback', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const footer = page.locator('footer'),
    opener = footer.getByRole('button', { name: 'Open full player' });
  const dialog = page.getByRole('dialog', { name: 'Now playing', exact: true });
  await swipe(page, opener, 70, -10);
  await expect(dialog).toHaveCount(0);
  await swipe(page, opener, 0, -100, true);
  await expect(dialog).toHaveCount(0);
  await swipe(page, footer.getByRole('button', { name: 'Pause', exact: true }), 0, -140);
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await dialog.getByLabel('Track progress', { exact: true }).scrollIntoViewIfNeeded();
  await swipe(page, dialog.getByLabel('Track progress', { exact: true }), 0, -80);
  await expect(dialog).toBeVisible();
  await dialog.evaluate((element) => {
    element.scrollTop = 0;
  });
  await swipe(page, dialog.locator('.player-controls'), 0, 100);
  await expect(dialog).toHaveCount(0);
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/collections$/);
  await expect(opener).toBeFocused();
});

test('expanded player scrolls naturally before a downward swipe dismisses it at the top', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 480 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await page.getByRole('button', { name: 'Open full player' }).click();
  const dialog = page.getByRole('dialog', { name: 'Now playing', exact: true });
  await expect(dialog.getByRole('button', { name: 'Close full player' })).toBeFocused();
  await expect
    .poll(() => dialog.evaluate((element) => element.scrollHeight - element.clientHeight))
    .toBeGreaterThan(60);
  await dialog.evaluate((element) => {
    element.scrollTop = 60;
  });
  await expect.poll(() => dialog.evaluate((element) => element.scrollTop)).toBe(60);
  await swipe(page, dialog.locator('.player-art'), 0, 80);
  await expect(dialog).toBeVisible();
  await expect.poll(() => dialog.evaluate((element) => element.scrollTop)).toBeLessThan(60);
  await dialog.evaluate((element) => {
    element.scrollTop = 0;
  });
  await swipe(page, dialog.locator('.player-heading'), 0, 120);
  await expect(dialog).toHaveCount(0);
});

test('Now Playing actions share track permissions and Escape closes the menu before the player', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await page.getByRole('button', { name: 'Open full player' }).click();
  const dialog = page.getByRole('dialog', { name: 'Now playing', exact: true });
  const actions = dialog.getByRole('button', { name: 'Track actions' });
  await actions.click();
  await expect(page.getByRole('menuitem', { name: 'Track details', exact: true })).toBeVisible();
  await expect(
    page.getByRole('menuitem', { name: 'Remove from collections', exact: true }),
  ).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await expect(actions).toBeFocused();
  await actions.click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Toggle Queue' }).click();
  await expect(page.getByRole('list', { name: 'Playing queue' }).getByRole('listitem')).toHaveCount(
    2,
  );
});
