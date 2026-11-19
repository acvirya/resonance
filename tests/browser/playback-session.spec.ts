import { expect, test, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';

async function queueSaved(page: Page, count: number) {
  await expect
    .poll(() =>
      page.evaluate(async () => {
        const db = await new Promise<IDBDatabase>((resolve, reject) => {
          const request = indexedDB.open('resonance-playback', 1);
          request.onsuccess = () => resolve(request.result);
          request.onerror = () => reject(request.error);
        });
        try {
          return await new Promise<number>((resolve) => {
            const transaction = db.transaction(['state', 'chunks'], 'readonly');
            const request = transaction.objectStore('state').get('queue');
            let count = 0;
            request.onsuccess = () => {
              const header = request.result;
              if (!header) return;
              for (let i = 0; i < header.chunks; i++) {
                const chunk = transaction.objectStore('chunks').get(`${header.revision}:${i}`);
                chunk.onsuccess = () => {
                  count += chunk.result?.length ?? 0;
                };
              }
            };
            transaction.oncomplete = () => resolve(count);
          });
        } finally {
          db.close();
        }
      }),
    )
    .toBe(count);
}

for (const playing of [false, true]) {
  test(`reload retains the queue, position and settings while ${playing ? 'playing' : 'paused'}`, async ({
    page,
  }) => {
    await installTauriFixture(page, { trackCount: 3 });
    await page.goto('/collections');
    await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
    const footer = page.locator('footer');
    await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
    await footer.getByRole('button', { name: 'Next', exact: true }).click();
    await expect(footer.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
    await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    const progress = footer.getByLabel('Track progress', { exact: true });
    await progress.fill('12');
    await progress.dispatchEvent('change');
    await footer.getByLabel('Volume', { exact: true }).fill('35');
    await footer.getByRole('button', { name: 'Shuffle off', exact: true }).click();
    await footer.getByRole('button', { name: 'Repeat off', exact: true }).click();
    await queueSaved(page, 2);
    if (playing) {
      await footer.getByRole('button', { name: 'Play', exact: true }).click();
      await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
    }
    await page.reload();
    await expect(footer.getByRole('heading', { name: 'Song 00001' })).toBeVisible();
    await expect(footer.getByLabel('Volume', { exact: true })).toHaveValue('35');
    await expect(footer.getByRole('button', { name: 'Shuffle on', exact: true })).toBeVisible();
    await expect(footer.getByRole('button', { name: 'Repeat queue', exact: true })).toBeVisible();
    await expect(
      footer.getByRole('button', { name: playing ? 'Pause' : 'Play', exact: true }),
    ).toBeVisible();
    await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThanOrEqual(12);
    if (playing) await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    else {
      const calls = await page.evaluate(
        () => (window as unknown as { __calls: { command: string }[] }).__calls,
      );
      expect(calls.filter((c) => c.command === 'resolve_stream')).toHaveLength(0);
      await progress.fill('15');
      await progress.dispatchEvent('change');
      await footer.getByRole('button', { name: 'Play', exact: true }).click();
      await expect.poll(async () => Number(await progress.inputValue())).toBeGreaterThanOrEqual(15);
      await footer.getByRole('button', { name: 'Pause', exact: true }).click();
    }
    await footer.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
    const queue = page.getByRole('list', { name: 'Playing queue', exact: true });
    await expect(queue.getByRole('listitem')).toHaveCount(2);
    await expect(queue.getByRole('button').first()).toHaveAttribute(
      'aria-label',
      'Play Song 00000',
    );
    await page.getByTitle('Clear Queue', { exact: true }).click();
    await queueSaved(page, 0);
    await page.reload();
    await expect(footer.getByRole('heading', { name: 'No Track Selected' })).toBeVisible();
  });
}

test('a new app document restores paused', async ({ page, context }) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await queueSaved(page, 1);
  const next = await context.newPage();
  await installTauriFixture(next);
  await next.goto('/collections');
  await expect(
    next.locator('footer').getByRole('heading', { name: 'YouTube Fixture' }),
  ).toBeVisible();
  await expect(
    next.locator('footer').getByRole('button', { name: 'Play', exact: true }),
  ).toBeVisible();
});

test('corrupt playback settings do not prevent startup or playback', async ({ page }) => {
  await installTauriFixture(page);
  await page.addInitScript(() => localStorage.setItem('resonance.v1.playback', '{broken'));
  await page.goto('/collections');
  await expect(
    page.locator('footer').getByRole('heading', { name: 'No Track Selected' }),
  ).toBeVisible();
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(
    page.locator('footer').getByRole('button', { name: 'Pause', exact: true }),
  ).toBeVisible();
});

test('restores the committed queue when the local checkpoint is from an older revision', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const footer = page.locator('footer');
  await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await queueSaved(page, 1);
  const storedCheckpoint = () => page.evaluate(() => localStorage.getItem('resonance.v1.playback'));
  await expect.poll(storedCheckpoint).toContain('YouTube Fixture');
  const stale = (await storedCheckpoint())!;
  await footer.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  await page.getByTitle('Clear Queue', { exact: true }).click();
  await queueSaved(page, 0);
  await page.addInitScript((older) => localStorage.setItem('resonance.v1.playback', older), stale);
  await page.reload();
  await expect
    .poll(async () => JSON.parse((await storedCheckpoint()) ?? '{}').queueEmpty)
    .toBe(true);
  await expect(footer.getByRole('heading', { name: 'No Track Selected' })).toBeVisible();
});

test('saves and restores a 5000-track queue without serializing it to localStorage', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.addInitScript(() => {
    if (localStorage.getItem('resonance.v1.playlists')) return;
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([
        {
          id: 'session',
          name: 'Session',
          tracks: Array.from({ length: 5000 }, (_, i) => ({
            id: `youtube:${String(i).padStart(11, '0')}`,
            youtubeId: String(i).padStart(11, '0'),
            title: `Session ${i}`,
            duration: 30,
            source: 'youtube',
          })),
        },
      ]),
    );
  });
  await page.goto('/playlists/session');
  await expect(page.getByRole('row', { name: 'Play Session 0', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Play all', exact: true }).click();
  await page.locator('footer').getByRole('button', { name: 'Pause', exact: true }).click();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await queueSaved(page, 5000);
  expect(
    await page.evaluate(() => localStorage.getItem('resonance.v1.playback')?.length),
  ).toBeLessThan(2000);
  await page.reload();
  await page.locator('footer').getByRole('button', { name: 'Toggle Queue', exact: true }).click();
  const queue = page.getByRole('list', { name: 'Playing queue', exact: true });
  await expect(queue.getByRole('listitem').first()).toHaveAttribute('aria-setsize', '5000');
  await queue.getByRole('button').first().focus();
  await page.keyboard.press('End');
  await expect(queue.getByRole('button', { name: 'Play Session 4999', exact: true })).toBeFocused();
});
