import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('listening totals are available globally and for an individual track', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', trackCount: 3 });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Events Log', exact: true }).click();
  const global = page.getByRole('region', { name: 'Listening statistics' });
  await expect(global.getByText('Unique tracks')).toHaveCount(3);
  await expect(global.getByText('8', { exact: true })).toHaveCount(3);

  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  const dialog = page.getByRole('dialog', { name: 'Track details' });
  await expect(dialog.getByText('Song 00000')).toBeVisible();
  const stats = dialog.getByRole('region', { name: 'Playing statistics' });
  const statistic = (label: string) =>
    stats.getByText(label, { exact: true }).locator('xpath=following-sibling::dd');
  await expect(statistic('Plays')).toHaveText('2');
  await expect(statistic('Time listened')).toHaveText('1m 30s');
  await expect(statistic('Skipped with Next')).toHaveText('1');
  await expect(dialog.getByText('Unique tracks')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('refresh replaces pruned details and stops paging when the action shrinks', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/settings');
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__;
    const invoke = api.invoke;
    let reads = 0;
    api.invoke = async (command: string, args: { after?: number }) => {
      const common = { actionId: 'change', origin: 'user', occurredAt: Date.now() };
      if (command === 'events_actions') {
        reads++;
        return [{ ...common, label: 'Bulk change', lastSequence: 101, eventCount: reads === 1 ? 101 : 2 }];
      }
      if (command === 'events_detail') {
        const sequences = reads === 1 ? Array.from({ length: 100 }, (_, i) => i + 1) : [101];
        return sequences.filter((sequence) => sequence > (args.after ?? 0)).map((sequence) => ({
          ...common, sequence, eventId: 'event-' + sequence, eventType: 'collection_add',
          schemaVersion: 1, payload: {},
        }));
      }
      return invoke(command, args);
    };
  });
  await page.getByRole('link', { name: 'Events Log', exact: true }).click();
  const log = page.getByRole('region', { name: 'Events Log' });
  await log.getByRole('button', { name: /Bulk change/ }).click();
  const details = log.getByRole('list', { name: 'Recorded events' }).getByRole('listitem');
  await expect(details).toHaveCount(100);
  const more = log.getByRole('button', { name: 'Load more events' });
  await more.click();
  await expect(more).toHaveCount(0);
  await log.getByRole('button', { name: 'Refresh' }).click();
  await expect(details).toHaveCount(1);
  await expect(details).toContainText('event-101');
  await expect(log.getByRole('button', { name: /Bulk change/ })).toContainText('1 event');
  await expect(more).toHaveCount(0);
});

test('an invalid legacy timestamp leaves actions and details readable', async ({ page }) => {
  await installTauriFixture(page);
  await page.goto('/settings');
  await page.evaluate(() => localStorage.setItem('fixture-event-log', JSON.stringify([{
    actionId: 'legacy', label: 'Legacy change', actionOrigin: 'user', eventId: 'old',
    sequence: 1, origin: 'user', occurredAt: Number.MAX_SAFE_INTEGER, eventType: 'favorite_add',
    payload: {}, schemaVersion: 1,
  }])));
  await page.reload();
  await page.getByRole('link', { name: 'Events Log', exact: true }).click();
  await page.getByRole('button', { name: /Legacy change.*Unknown date/ }).click();
  await expect(page.getByRole('list', { name: 'Recorded events' })).toContainText('Unknown date');
});

test('settings exports history and characteristics to separate SQLite files', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 3 });
  await page.goto('/settings/storage');
  await page.locator('#snapshots summary').click();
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
  await page.getByRole('link', { name: 'Events Log', exact: true }).click();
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
  await expect(page.getByRole('button', { name: /Seek playback/ })).toHaveCount(0);

  await page.reload();
  await action.click();
  await expect(events.getByRole('listitem')).toHaveCount(5);
});
