import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { swipe } from './swipe';

test.use({ hasTouch: true });

for (const [platform, width] of [['android', 320], ['ios', 1024]] as const) {
  test(`${platform} exposes recommendation settings without using the extraction worker`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { platform });
    await page.goto('/settings');
    await expect(page.getByRole('link', { name: 'Metadata Manager' })).toHaveCount(0);
    await page.getByRole('link', { name: 'Recommendation System' }).tap();
    const offline = page.getByRole('switch', { name: 'Enable Offline Recommendations' });
    await offline.tap();
    await expect(offline).toBeChecked();
    await expect(page.getByRole('region', { name: 'Audio extraction' })).toHaveCount(0);
    const commands = await page.evaluate(() =>
      (window as unknown as { __calls: { command: string }[] }).__calls.map(({ command }) => command),
    );
    expect(commands).toContain('recommendation_set_settings');
    expect(commands).not.toContain('recommendation_extraction_status');
  });

  test(`${platform} keeps bottom navigation and the mobile player at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page, { platform });
    await page.goto('/collections');

    const navigation = page.getByRole('navigation', { name: 'Bottom navigation' });
    const player = page.getByRole('contentinfo', { name: 'Music player' });
    const fullPlayer = page.getByRole('dialog', { name: 'Now playing' });
    await expect(navigation.getByRole('link')).toHaveCount(4);
    const libraryTab = navigation.getByRole('link', { name: 'Library' });
    const settingsTab = navigation.getByRole('link', { name: 'Settings' });
    const transparent = 'rgba(0, 0, 0, 0)';
    await expect(libraryTab).not.toHaveCSS('background-color', transparent);
    await expect(libraryTab.locator('span').first()).toHaveCSS('background-color', transparent);
    await expect(settingsTab).toHaveCSS('background-color', transparent);
    await expect(navigation.getByRole('link', { name: 'Library' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    await expect(page.getByLabel('Title bar')).toHaveCount(0);
    await expect(page.getByRole('navigation', { name: 'Main navigation' })).toHaveCount(0);

    await expect(page.getByRole('button', { name: 'Actions for YouTube Fixture' })).toBeVisible();
    await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).tap();
    await expect(player.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    await expect(player.getByRole('button', { name: 'Add to favorites', exact: true })).toBeVisible();
    await expect(player.getByRole('button')).toHaveCount(3);
    await expect(player.getByRole('slider')).toHaveCount(0);

    await player.getByRole('button', { name: 'Open full player' }).tap();
    await expect(fullPlayer).toBeVisible();
    await expect.poll(async () => (await fullPlayer.boundingBox())?.y).toBe(0);
    await page.setViewportSize({ width: 1100, height: 800 });
    await expect(fullPlayer).toBeVisible();
    await fullPlayer.getByRole('button', { name: 'Toggle Queue' }).tap();
    const drawer = page.getByRole('dialog', { name: 'Playing tracks' });
    const handle = drawer.getByRole('button', { name: 'Close playing tracks' });
    await expect(handle).toBeVisible();
    await expect.poll(async () => (await drawer.boundingBox())?.width).toBe(1100);
    await drawer.getByRole('button', { name: 'Clear Queue' }).tap();
    await expect(drawer.getByText(/The queue is empty/)).toBeVisible();
    await swipe(page, handle, 0, 120);
    await expect(drawer).toHaveCount(0);
    await settingsTab.tap();
    await expect(settingsTab).toHaveAttribute('aria-current', 'page');
    await expect(settingsTab).not.toHaveCSS('background-color', transparent);
    await expect(libraryTab).toHaveCSS('background-color', transparent);
    await page.getByRole('link', { name: 'General' }).tap();
    await page.locator('#undo summary').click();
    const undo = page.getByRole('region', { name: 'Undo changes' });
    await undo.getByRole('button', { name: 'Undo Clear queue' }).tap();
    await expect(undo.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();
    await expect(player.getByText('YouTube Fixture', { exact: true })).toBeVisible();
    await expect(page.getByRole('region', { name: 'Window preferences' })).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(1100);
    const commands = await page.evaluate(() =>
      (window as unknown as { __calls: { command: string }[] }).__calls.map(({ command }) => command),
    );
    for (const command of ['desktop_status', 'notify_track', 'set_close_behavior']) {
      expect(commands).not.toContain(command);
    }
    expect(commands.includes('update_status')).toBe(platform === 'android');

    await swipe(page, player, 0, -100);
    await expect(fullPlayer).toBeVisible();
    await page.goBack();
    await expect(player).toBeVisible();
  });
}
