import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('duplicate queue entries retain one active row and share Undo between the title bar and Settings', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  for (let i = 0; i < 2; i++) {
    await page.getByRole('button', { name: 'Actions for YouTube Fixture', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  }
  await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  const drawer = page.getByRole('dialog', { name: 'Playing tracks', exact: true });
  await expect(drawer.locator('[data-queue-index]')).toHaveCount(3);
  await expect(drawer.locator('[data-current=true]')).toHaveCount(1);
  await drawer.getByRole('button', { name: 'Play YouTube Fixture', exact: true }).nth(1).click();
  await expect(drawer.locator('[data-current=true]')).toHaveAttribute('data-queue-index', '1');
  await drawer.getByRole('button', { name: 'Actions for YouTube Fixture', exact: true }).first().click();
  await page.getByRole('menuitem', { name: 'Remove from Queue', exact: true }).click();
  await expect(drawer.locator('[data-current=true]')).toHaveAttribute('data-queue-index', '0');
  await page
    .getByRole('button', { name: 'Dismiss playing tracks' })
    .click({ position: { x: 5, y: 5 } });
  await page.getByRole('button', { name: 'Resonance menu', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Undo Remove from queue', exact: true }).click();
  await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  await expect(drawer.locator('[data-queue-index]')).toHaveCount(3);
  await expect(drawer.locator('[data-current=true]')).toHaveAttribute('data-queue-index', '1');
  await drawer.getByRole('button', { name: 'Clear Queue', exact: true }).click();
  await expect(drawer.getByText(/The queue is empty/)).toBeVisible();
  await page
    .getByRole('button', { name: 'Dismiss playing tracks' })
    .click({ position: { x: 5, y: 5 } });
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'General' }).click();
  await page.locator('#undo summary').click();
  const undo = page.getByRole('region', { name: 'Undo changes' });
  await undo.getByRole('button', { name: 'Undo Clear queue', exact: true }).click();
  await expect(undo.getByRole('button', { name: 'Undo Clear queue', exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  await expect(drawer.locator('[data-queue-index]')).toHaveCount(3);
  await expect(drawer.locator('[data-current=true]')).toHaveCount(1);
});
