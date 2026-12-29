import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Error Log persists playback diagnostics and removes entries older than 30 days', async ({
  page,
}) => {
  const consoleErrors: string[] = [];
  page.on('console', (message) => {
    if (message.type() === 'error') consoleErrors.push(message.text());
  });
  await installTauriFixture(page, {
    playbackError: 'Fixture playback failure https://user:pass@example.test/audio?token=hidden',
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Retry', exact: true })).toBeVisible();
  await expect(page.getByText(/Fixture playback failure/).first()).toContainText(
    'https://example.test/audio',
  );
  expect(consoleErrors.some((message) => /user:pass|token=hidden/.test(message))).toBe(false);

  await page.goto('/settings/errors');
  const entries = page.getByRole('list', { name: 'Recorded errors' });
  await expect(entries).toContainText('Playback');
  await expect(entries).toContainText('Fixture playback failure https://example.test/audio');
  await expect(entries).not.toContainText('token=hidden');
  await expect(entries).not.toContainText('user:pass');

  const filter = page.getByRole('searchbox', { name: 'Filter loaded errors' });
  await filter.fill('unrelated message');
  await expect(page.getByText('No matching errors in the loaded history.')).toBeVisible();
  await filter.fill('PLAYBACK');
  await expect(entries).toContainText('Fixture playback failure');
  await filter.clear();

  const old = await page.evaluate(async () => {
    const request = indexedDB.open('resonance-error-log');
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    const entry = { id: 'expired', at: Date.now() - 31 * 86400000, message: 'Expired error' };
    await new Promise<void>((resolve, reject) => {
      const transaction = db.transaction('errors', 'readwrite');
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
      transaction.objectStore('errors').put(entry);
    });
    db.close();
    return [entry.at, entry.id];
  });
  await page.reload();
  await expect(entries).toContainText('Fixture playback failure');
  await expect(entries).not.toContainText('Expired error');
  expect(
    await page.evaluate(
      (key) =>
        new Promise((resolve, reject) => {
          const open = indexedDB.open('resonance-error-log');
          open.onerror = () => reject(open.error);
          open.onsuccess = () => {
            const db = open.result;
            const request = db.transaction('errors').objectStore('errors').count(key);
            request.onsuccess = () => {
              db.close();
              resolve(request.result);
            };
            request.onerror = () => {
              db.close();
              reject(request.error);
            };
          };
        }),
      old,
    ),
  ).toBe(0);
});
