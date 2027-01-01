
import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('reports local playback once per session and stops tracking when paused', async ({ page }) => {
  await installTauriFixture(page, {
    trackCount: 1,
    downloadedTrackIds: ['fixture0001'],
    playbackDurations: { fixture0001: 30 },
    playbackDelay: 150,
  });
  await page.goto('/collections');
  const updates = () => page.evaluate(() => {
    const calls = (window as Window & { __calls?: { command: string; args: { session: string; status: string } }[] }).__calls!;
    return calls.filter(call => call.command === 'update_playback_task' && call.args.status !== 'stopped')
      .map(call => call.args);
  });
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect.poll(async () => (await updates()).map(item => item.status)).toEqual(['loading', 'playing']);
  const [loading, playing] = await updates();
  expect(playing.session).toEqual(loading.session);
  await page.locator('footer').getByRole('button', { name: 'Pause', exact: true }).click();
  await expect.poll(() => page.evaluate(() => {
    const calls = (window as Window & { __calls?: { command: string; args: unknown }[] }).__calls!;
    return calls.filter(call => call.command === 'update_playback_task').at(-1)?.args;
  })).toEqual({ session: playing.session, status: 'stopped' });
});

test('shows a task only once when active and history reads overlap', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.addInitScript(() => {
    const task = { id: 3, kind: 'playback', startedAt: 123, elapsedMs: 500, waitMs: 0 };
    sessionStorage.setItem('fixture-active-tasks', JSON.stringify([{ ...task, state: 'running' }]));
    sessionStorage.setItem('fixture-task-history', JSON.stringify([{ ...task, state: 'completed' }]));
  });
  await page.goto('/settings/tasks');
  await expect(page.getByText('#3 playback')).toBeVisible();
  await expect(page.locator('#recent summary')).toContainText('0 tasks this session');
});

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
