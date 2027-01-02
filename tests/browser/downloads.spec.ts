import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { navigate } from './navigation';

test('automatic downloads recover from a full disk without reloading or creating duplicate jobs', async ({
  page,
}) => {
  await installTauriFixture(page, {
    lowDisk: true,
    downloadFailures: 1,
    downloadFailureMessage: 'Disk space is low. Required free space: 300000000 bytes.',
  });
  await page.goto('/collections');
  await navigate(page, 'Settings');
  await page.getByRole('link', { name: 'General' }).click();
  await page.getByRole('button', { name: 'Automatic downloads', exact: true }).click();
  await page.getByRole('option', { name: 'All Collections', exact: true }).click();
  await page.getByRole('button', { name: 'Confirm automatic downloads' }).click();
  await navigate(page, 'Downloads');
  await page.getByRole('tab', { name: 'Download History' }).click();
  const jobs = page.getByRole('list', { name: 'Download jobs' });
  await expect(jobs).toContainText('Waiting for disk space');
  await page.getByLabel('Filter download history').selectOption('queue');
  const calls = (command: string) =>
    page.evaluate((name) => {
      const scope = window as Window & {
        __calls?: { command: string; args: { jobId?: string; requiredBytes?: number } }[];
      };
      return scope.__calls!.filter((call) => call.command === name).map((call) => call.args);
    }, command);
  await expect
    .poll(() => calls('storage_can_resume'), { timeout: 10_000 })
    .toMatchObject([{ requiredBytes: 300000000 }]);
  expect(await calls('download_track')).toHaveLength(1);
  await page.evaluate(() => {
    (window as Window & { __diskReady?: boolean }).__diskReady = true;
  });
  await expect(jobs).toHaveCount(0, { timeout: 15_000 });
  await page.getByLabel('Filter download history').selectOption('completed');
  await expect(jobs).toContainText('completed');
  const transfers = await calls('download_track');
  expect(transfers).toHaveLength(2);
  expect(transfers[0].jobId).toBe(transfers[1].jobId);
  await expect(jobs.getByRole('listitem')).toHaveCount(1);
});

test('transient source failures wait and recover on the same durable download job', async ({
  page,
}) => {
  await installTauriFixture(page, {
    downloadFailures: 1,
    downloadFailureMessage: 'Connection timed out',
  });
  await page.clock.install();
  await page.goto('/collections');
  await page.getByLabel('Actions for YouTube Fixture', { exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download YouTube Fixture', exact: true }).click();
  await navigate(page, 'Downloads');
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  await expect(page.getByRole('list', { name: 'Download jobs' })).toContainText(
    'Waiting for connection',
  );
  await page.clock.fastForward(2000);
  await expect(page.getByRole('list', { name: 'Download jobs' })).toContainText('completed', {
    timeout: 10_000,
  });
  const calls = await page.evaluate(() =>
    (window as any).__calls.filter((c: any) => c.command === 'download_track'),
  );
  expect(calls).toHaveLength(2);
  expect(calls[0].args.jobId).toBe(calls[1].args.jobId);
  await expect(page.getByRole('list', { name: 'Download jobs' }).getByRole('listitem')).toHaveCount(
    1,
  );
});

test('HTTP 403 shows a cooldown and resumes the same download', async ({ page }) => {
  await installTauriFixture(page, {
    downloadFailures: 1,
    downloadFailureMessage: 'The audio server returned HTTP 403 Forbidden',
  });
  await page.clock.install();
  await page.goto('/collections');
  await page.getByLabel('Actions for YouTube Fixture', { exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download YouTube Fixture', exact: true }).click();
  await navigate(page, 'Downloads');
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  const jobs = page.getByRole('list', { name: 'Download jobs' });
  await expect(jobs).toContainText('HTTP 403 · Retrying after cooldown');
  const calls = () =>
    page.evaluate(() =>
      (window as any).__calls.filter((call: any) => call.command === 'download_track'),
    );
  expect(await calls()).toHaveLength(1);
  await page.clock.fastForward(60_000);
  await expect(jobs).toContainText('completed');
  const transfers = await calls();
  expect(transfers).toHaveLength(2);
  expect(transfers[0].args.jobId).toBe(transfers[1].args.jobId);
  await expect(jobs.getByRole('listitem')).toHaveCount(1);
});

test('undoing Clear history keeps recovered downloads in order across reloads', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/downloads?tab=history');
  await page.evaluate(async () => {
    const modulePath = '/src/lib/downloads/download-session.ts';
    const { downloadRepository } = await import(modulePath);
    await downloadRepository.apply({
      upsert: ['failed', 'interrupted', 'cancelled'].map((stage, index) => {
        const youtubeId = `History000${index}`;
        return {
          jobId: `history-${index}`, stage, percent: null,
          track: { id: `youtube:${youtubeId}`, youtubeId, title: `Job ${index}`, source: 'youtube', duration: 30 },
        };
      }),
      remove: [],
    });
  });
  await page.reload();
  const jobs = page.getByRole('list', { name: 'Download jobs' }).getByRole('listitem');
  const clear = page.getByRole('button', { name: 'Clear download history' });
  await expect(jobs).toHaveCount(3);
  await clear.click();
  await expect(jobs).toHaveCount(1);
  await expect(clear).toBeDisabled();
  await page.getByRole('button', { name: 'Resonance menu', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Undo Clear download history' }).click();
  await expect(jobs).toContainText(['Job 0', 'Job 1', 'Job 2']);
  await expect(page.getByText('Undo Clear download history', { exact: true })).toBeVisible();
  await page.reload();
  await expect(jobs).toContainText(['Job 0', 'Job 1', 'Job 2']);
});

test('a completed download from a missing catalogue row can be retried after reload', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/downloads?tab=history');
  await page.evaluate(async () => {
    const modulePath = '/src/lib/downloads/download-session.ts';
    const { downloadRepository } = await import(/* @vite-ignore */ modulePath);
    await downloadRepository.apply({
      upsert: [
        {
          jobId: 'recovered-job',
          stage: 'completed',
          percent: 100,
          track: {
            id: 'youtube:LostRow0001',
            youtubeId: 'LostRow0001',
            title: 'Recovered download',
            source: 'youtube',
            duration: 1,
            inLibrary: true,
            downloaded: true,
          },
        },
      ],
      remove: [],
    });
  });
  await page.reload();
  const jobs = page.getByRole('list', { name: 'Download jobs' });
  await jobs.getByRole('button', { name: 'Retry download Recovered download' }).click();
  await expect(jobs).toContainText('completed');
  await expect(jobs.getByRole('listitem')).toHaveCount(1);
  const calls = await page.evaluate(() => (window as any).__calls);
  expect(calls.find((call: any) => call.command === 'download_track').args.jobId).toBe(
    'recovered-job',
  );
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`Downloads chips separate offline music from history at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page);
    await page.goto('/collections');
    await expect(page.getByRole('button', { name: 'Available offline' })).toHaveCount(0);
    await page.getByLabel('Actions for YouTube Fixture', { exact: true }).click();
    await page.getByRole('menuitem', { name: 'Download YouTube Fixture', exact: true }).click();
    await expect(page.getByRole('img', { name: 'Available offline' })).toBeVisible();
    await navigate(page, 'Downloads');
    await expect(page.locator('aside[aria-label="Navigation"] a[href="/downloads"]')).toHaveCount(
      0,
    );
    const downloaded = page.getByRole('tab', { name: 'Downloaded', exact: true });
    const history = page.getByRole('tab', { name: 'Download History', exact: true });
    async function expectNoOverflow() {
      const dimensions = await page.evaluate(() => ({
        width: innerWidth,
        scroll: document.documentElement.scrollWidth,
        main: document.querySelector('main')!.clientWidth,
        content: document.querySelector('main')!.scrollWidth,
      }));
      expect(dimensions.scroll).toBeLessThanOrEqual(dimensions.width);
      expect(dimensions.content).toBeLessThanOrEqual(dimensions.main);
    }
    await expect(downloaded).toHaveAttribute('aria-selected', 'true');
    await expect(
      page.getByRole('tabpanel').getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('list', { name: 'Download jobs' })).toHaveCount(0);
    await expectNoOverflow();
    await expect(page.getByRole('link', { name: 'Back to Library' })).toHaveAttribute('href', '/library');
    if (width < 1024) {
      const sort = page.getByRole('combobox', { name: 'Sort tracks by' });
      await sort.selectOption('duration');
      await expect(sort).toHaveValue('duration');
    } else {
      await page.getByRole('button', { name: 'Sort by Duration' }).click();
      await expect(page.getByRole('button', { name: 'Duration, sorted by Duration ascending' })).toBeVisible();
    }
    await downloaded.focus();
    await page.keyboard.press('ArrowRight');
    await expect(history).toBeFocused();
    await expect(history).toHaveAttribute('aria-selected', 'true');
    await expect(page.getByRole('list', { name: 'Download jobs' })).toContainText('completed');
    await expectNoOverflow();
    await page.reload();
    await expect(history).toHaveAttribute('aria-selected', 'true');
    await page.getByRole('button', { name: 'Clear download history' }).click();
    await expect(page.getByRole('list', { name: 'Download jobs' })).toHaveCount(0);
    await downloaded.click();
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
    await page.getByLabel('Search downloaded tracks', { exact: true }).fill('missing');
    await expect(page.getByRole('row', { name: /^Play / })).toHaveCount(0);
    await page.getByLabel('Clear search').click();
    await page.getByLabel('Actions for YouTube Fixture', { exact: true }).click();
    await page.getByRole('menuitem', { name: 'Delete download', exact: true }).click();
    await expect(page.getByText('No tracks available offline', { exact: true })).toBeVisible();
    await expectNoOverflow();
    await navigate(page, 'Collections');
    await expect(
      page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }),
    ).toBeVisible();
  });
}

test('removing one waiting track cancels its download plan without stopping other downloads', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 5, downloadDelay: 60_000 });
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Actions for Song 00000', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Select track', exact: true }).click();
  await page.getByRole('button', { name: 'Select All', exact: true }).click();
  await page.getByLabel('Actions for selected tracks').click();
  await page.getByRole('menuitem', { name: 'Download selected', exact: true }).click();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).__calls.filter((c: any) => c.command === 'download_track').length,
      ),
    )
    .toBe(1);
  await page.getByLabel('Clear track selection').click();
  await page.getByRole('button', { name: 'Actions for Song 00004', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Remove from collections', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', {
      name: 'Remove from Collections',
      exact: true,
    })
    .click();
  await expect(page.getByRole('list', { name: 'Track list' }).getByRole('row')).toHaveCount(4);
  await navigate(page, 'Downloads');
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  const jobs = page.getByRole('list', { name: 'Download jobs' });
  await expect(jobs.getByRole('listitem')).toHaveCount(5);
  await expect(page.getByLabel('Cancel download Song 00000')).toBeVisible();
  await expect(page.getByLabel('Cancel download Song 00001')).toBeVisible();
  await expect(page.getByLabel('Retry download Song 00004')).toBeVisible();
  const filter = page.getByLabel('Filter download history');
  await filter.selectOption('queue');
  await expect(jobs.getByRole('listitem')).toHaveCount(4);
  await filter.selectOption('completed');
  await expect(jobs).toHaveCount(0);
  await filter.selectOption('all');
  await expect(jobs.getByRole('listitem')).toHaveCount(5);
  const calls = await page.evaluate(() => (window as any).__calls);
  expect(calls.filter((c: any) => c.command === 'download_track')).toHaveLength(1);
  const removal = calls.filter(
    (c: any) => c.command === 'track_batch' && c.args.action === 'remove',
  );
  expect(removal).toHaveLength(1);
  expect(removal[0].args.tracks.map((t: any) => t.title)).toEqual(['Song 00004']);
  await page.reload();
  await expect(page.getByLabel('Retry download Song 00004')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Resume interrupted downloads' })).toBeVisible();
});

test('restores interrupted downloads after reload and waits for an explicit resume', async ({
  page,
}) => {
  await installTauriFixture(page, { downloadDelay: 60_000 });
  await page.goto('/collections');
  await page.getByRole('button', { name: 'Actions for YouTube Fixture', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Download YouTube Fixture', exact: true }).click();
  await navigate(page, 'Downloads');
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  await expect(page.getByLabel('Cancel download YouTube Fixture')).toBeVisible();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Resume interrupted downloads' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Cancel all downloads' })).toBeDisabled();
  await page.getByRole('button', { name: 'Resume interrupted downloads' }).click();
  await expect(page.getByLabel('Cancel download YouTube Fixture')).toBeVisible();
  await page.getByRole('button', { name: 'Cancel all downloads' }).click();
});

test('playlist downloads share a bounded queue with cancellation, retry, and offline deletion', async ({
  page,
}) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await installTauriFixture(page, { holdDownloads: true, downloadFailures: 1 });
  await page.addInitScript(() =>
    localStorage.setItem(
      'resonance.v1.playlists',
      JSON.stringify([
        {
          id: 'batch',
          name: 'Offline mix',
          tracks: Array.from({ length: 5 }, (_, n) => ({
            id: `youtube:abcdefghij${n}`,
            youtubeId: `abcdefghij${n}`,
            source: 'youtube',
            title: `Song ${n}`,
            duration: 30,
          })),
        },
      ]),
    ),
  );
  await page.goto('/playlists/batch');
  await page.getByRole('button', { name: 'Download playlist', exact: true }).click();
  await page
    .getByRole('navigation', { name: 'Bottom navigation' })
    .getByRole('link', { name: 'Library', exact: true })
    .click();
  await page.getByRole('link', { name: 'Downloads', exact: true }).click();
  await page.getByRole('tab', { name: 'Download History', exact: true }).click();
  await page.getByLabel('Filter download history').selectOption('error');
  await expect(page.getByLabel('Retry download Song 0')).toBeVisible();
  await page.getByLabel('Filter download history').selectOption('all');
  await expect(page.getByLabel('Cancel download Song 4')).toBeVisible();
  await page.getByLabel('Cancel download Song 4').click();
  await expect(page.getByLabel('Retry download Song 4')).toBeVisible();
  await page.getByRole('button', { name: 'Cancel all downloads' }).click();
  await expect(page.getByRole('button', { name: 'Cancel all downloads' })).toBeDisabled();
  await page.getByLabel('Retry download Song 0').click();
  await expect(page.getByText('Song 0', { exact: true })).toHaveCount(1);
  await expect(page.getByLabel('Download progress for Song 0')).toHaveAttribute('value', '50');
  await page.evaluate(() =>
    (window as unknown as { __finishFixtureDownloads: () => void }).__finishFixtureDownloads(),
  );
  await expect(page.getByLabel('Delete download Song 0')).toBeEnabled({ timeout: 10000 });
  expect(
    await page.evaluate(() => (window as unknown as { __maxDownloads: number }).__maxDownloads),
  ).toBe(1);
  await page.getByLabel('Delete download Song 0').click();
  await expect(page.getByLabel('Delete download Song 0')).toBeDisabled();
  await page.goto('/collections');
  await expect(page.getByRole('row', { name: 'Play Song 0', exact: true })).toBeVisible();
});
