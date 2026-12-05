import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('settings exports history and characteristics to separate SQLite files', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/settings');
  await page.getByRole('button', { name: 'Export listening history' }).click();
  await expect(page.getByText('Listening history exported.')).toBeVisible();
  await page.getByRole('button', { name: 'Export track characteristics' }).click();
  await expect(page.getByText('Track characteristics exported.')).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem('events_export')))
    .toBe('/backup/resonance-events.sqlite');
  expect(await page.evaluate(() => localStorage.getItem('recommendation_export')))
    .toBe('/backup/resonance-characteristics.sqlite');
});

test('settings shows the ordered events from one playback action and retains them after reload', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).dblclick();
  const footer = page.locator('footer');
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  const progress = footer.getByRole('slider', { name: 'Track progress' });
  await progress.fill('16');
  await progress.blur();
  await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThan(16);
  await page.getByRole('row', { name: 'Play Song 00001', exact: true }).dblclick();
  await expect(footer.getByRole('heading', { name: 'Song 00001' })).toBeVisible();

  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Events Log', exact: true }).click();
  const action = page.getByRole('button', { name: /Play track.*5 events/ });
  await action.click();
  const events = page.getByRole('list', { name: 'Recorded events' });
  for (const [index, event] of [
    'queue_reset',
    'queue_add',
    'playback_skip',
    'playback_end',
    'playback_start',
  ].entries()) {
    await expect(
      events.getByRole('listitem').nth(index).getByText(event, { exact: true }),
    ).toBeVisible();
  }
  await expect(
    events.getByRole('listitem').nth(2).getByText('direct_play', { exact: true }),
  ).toBeVisible();
  const ended = events.getByRole('listitem').nth(3);
  const field = async (name: string) => {
    const value = await ended
      .locator('dt')
      .getByText(name, { exact: true })
      .locator('xpath=following-sibling::dd[1]')
      .textContent();
    return Number(value);
  };
  expect(await field('endPositionMs')).toBeGreaterThanOrEqual(16_000);
  expect(await field('playedMs')).toBeLessThan(16_000);
  const seekAction = page.getByRole('button', { name: /Seek playback.*1 event/ });
  await seekAction.click();
  await expect(page.getByText('playback_seek', { exact: true })).toBeVisible();

  await page.reload();
  await page.getByRole('button', { name: 'Events Log', exact: true }).click();
  await action.click();
  await expect(events.getByRole('listitem')).toHaveCount(5);
});
