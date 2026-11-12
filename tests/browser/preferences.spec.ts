import { test, expect } from '@playwright/test';
import { installTauriFixture } from './tauri';
test('sorting and managed cache preferences live in Settings, support keyboard and persist', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await installTauriFixture(page);
  await page.goto('/collections');
  await expect(page.getByLabel('Sort tracks')).toHaveCount(0);
  await page.goto('/settings');
  const sort = page.getByRole('button', { name: 'Sort tracks', exact: true });
  await sort.click();
  await expect(page.getByRole('option', { name: 'Judul' })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(sort).toHaveText('Artis');
  await expect(sort).toBeFocused();
  await expect(page.getByRole('button', { name: 'Download format' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Tambah folder' })).toHaveCount(0);
  await page.reload();
  await expect(sort).toHaveText('Artis');
  await expect(page.getByLabel('Enable online audio cache')).toBeChecked();
  await expect(page.getByLabel('Cached track limit')).toHaveValue('500');
  await page.getByLabel('Cached track limit').fill('0');
  await page.getByLabel('Enable online audio cache').uncheck();
  await page.reload();
  await expect(page.getByLabel('Cached track limit')).toHaveValue('0');
  await expect(page.getByLabel('Enable online audio cache')).not.toBeChecked();
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (
            window as unknown as { __calls: { command: string; args: { options?: unknown } }[] }
          ).__calls
            .filter((c) => c.command === 'configure_audio_cache')
            .at(-1)?.args.options,
      ),
    )
    .toEqual({ enabled: false, limit: 0 });

  await page.goto('/explore');
  await page.getByLabel('Search online').fill('fixture');
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page.getByRole('row', { name: 'Play Online Fixture' })).toBeVisible();
  await expect(page.getByLabel('Download preferences')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Play all results' })).toHaveCount(0);
});
