
import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('shows a task outcome, parent and waiting reason in settings', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.addInitScript(() => sessionStorage.setItem('fixture-task-history', JSON.stringify([{
    id: 9, parentId: 7, kind: 'youtube.download', state: 'failed', lastWait: 'cooldown',
    startedAt: 123, elapsedMs: 5500, waitMs: 5000,
  }])));
  await page.goto('/settings/tasks');
  await page.locator('#recent summary').click();
  const row = page.getByRole('region', { name: 'Recent tasks' }).getByRole('listitem');
  await expect(row).toContainText('#9 youtube.download');
  await expect(row).toContainText('Parent #7');
  await expect(row).toContainText('5000 ms waiting');
  await expect(row).toContainText('cooldown');
  await expect(row).toContainText('failed');
});
