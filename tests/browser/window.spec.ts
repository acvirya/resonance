import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { switchPlayerMode } from './player-mode';

test('custom title bar controls the native window and its mode menu supports keyboard access', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  const brand = page.getByRole('button', { name: 'Resonance menu', exact: true });
  await brand.focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('menuitem', { name: 'Mini player', exact: true })).toBeFocused();
  await expect(brand).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('Escape');
  await expect(brand).toBeFocused();
  await expect(brand).toHaveAttribute('aria-expanded', 'false');
  await brand.click();
  await page
    .getByRole('row', { name: 'Play YouTube Fixture', exact: true })
    .click({ button: 'right' });
  await expect(brand).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('menuitem', { name: 'Track details', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Maximize', exact: true }).click();
  await page.getByRole('button', { name: 'Restore window', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Maximize', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Minimize', exact: true }).click();
  await page.getByRole('button', { name: 'Close', exact: true }).click();
  const calls = await page.evaluate(() =>
    (
      window as unknown as { __calls: { command: string; args: { label?: string } }[] }
    ).__calls.filter((call) =>
      ['plugin:window|minimize', 'plugin:window|close', 'plugin:window|toggle_maximize'].includes(
        call.command,
      ),
    ),
  );
  expect(calls.map((call) => call.command)).toEqual([
    'plugin:window|toggle_maximize',
    'plugin:window|toggle_maximize',
    'plugin:window|minimize',
    'plugin:window|close',
  ]);
  expect(calls.every((call) => call.args.label === 'main')).toBe(true);
  await switchPlayerMode(page, 'Mini player');
  await expect(page.locator('main')).toHaveCount(0);
  await page.reload();
  await switchPlayerMode(page, 'Full player');
  await expect(page.locator('main')).toBeVisible();
});

test('persists the close preference and applies it to native close requests after reload', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/settings/general');
  const behavior = page.getByRole('button', { name: 'Close behavior', exact: true });
  await expect(behavior).toContainText('Hide to Tray');
  await behavior.click();
  await page.getByRole('option', { name: 'Quit application', exact: true }).click();
  await expect(behavior).toContainText('Quit application');
  await page.reload();
  await expect(behavior).toContainText('Quit application');
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (
            window as unknown as { __calls: { command: string; args: { behavior?: string } }[] }
          ).__calls
            .filter((call) => call.command === 'set_close_behavior')
            .at(-1)?.args.behavior,
      ),
    )
    .toBe('quit');
  await behavior.click();
  await page.getByRole('option', { name: 'Hide to Tray', exact: true }).click();
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (
            window as unknown as { __calls: { command: string; args: { behavior?: string } }[] }
          ).__calls
            .filter((call) => call.command === 'set_close_behavior')
            .at(-1)?.args.behavior,
      ),
    )
    .toBe('tray');
});
