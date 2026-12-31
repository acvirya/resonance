import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

const device = 'NVIDIA GeForce RTX 4050 Laptop GPU';

test('track details show vocal presence, arousal and the current audio tags', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', trackCount: 3 });
  await page.goto('/collections');
  const dialog = page.getByRole('dialog', { name: 'Track details' });
  const openDetails = async () => {
    await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click({ button: 'right' });
    await page.getByText('Track details', { exact: true }).click();
  };
  await openDetails();
  await expect(dialog.getByText('Audio analysis is not available for this track yet.')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await page.evaluate(() => sessionStorage.setItem('fixture-track-details', JSON.stringify({
    '00000000000': {
      arousal: 6.25,
      vocalPresence: 'present',
      tags: {
        genres: [{ label: 'Rock', tier: 'primary' }, { label: 'Pop', tier: 'secondary' }],
        moods: [{ label: 'Energetic', tier: 'primary' }],
      },
    },
  })));
  await openDetails();
  await expect(dialog.getByRole('list', { name: 'Primary genre' })).toHaveText('Rock');
  await expect(dialog.getByRole('list', { name: 'Secondary genre' })).toHaveText('Pop');
  const characteristics = dialog.locator('dl[aria-label="Audio characteristics"]');
  await expect(characteristics.getByRole('term')).toHaveText(['Vocal Presence', 'Arousal Level']);
  await expect(characteristics.locator('dd')).toHaveText(['Present', '6.3 / 9']);
  await expect(dialog.getByRole('list', { name: 'Primary mood' })).toHaveText('Energetic');
  await page.keyboard.press('Escape');
  await page.evaluate(() => sessionStorage.setItem('fixture-track-details', JSON.stringify({
    '00000000000': { arousal: 2, vocalPresence: 'instrumental', tags: { genres: [], moods: [] } },
  })));
  await openDetails();
  await expect(dialog.getByText('No genre met the duration threshold.')).toBeVisible();
  await expect(dialog.getByText('No mood met the duration threshold.')).toBeVisible();
  await expect(characteristics.locator('dd')).toHaveText(['Instrumental', '2.0 / 9']);
  await page.keyboard.press('Escape');
  await page.evaluate(() => sessionStorage.setItem('fixture-track-details', JSON.stringify({
    '00000000000': { arousal: 9, vocalPresence: 'unknown', tags: null },
  })));
  await openDetails();
  await expect(dialog.getByText('Genre and mood tags are not available yet.')).toBeVisible();
  await expect(characteristics.locator('dd')).toHaveText(['Unknown', '9.0 / 9']);
});

test('keeps the local recommendation toggle without a ranking version selector', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  await expect(page.getByRole('switch', { name: 'Enable Offline Recommendations' })).toBeVisible();
  await expect(page.getByLabel('Offline ranking', { exact: true })).toHaveCount(0);
  await page.locator('#matching summary').click();
  const similarity = page.getByRole('spinbutton', { name: 'Minimum similarity' });
  await expect(similarity).toHaveValue('0.8');
  await similarity.fill('0.92');
  await similarity.press('Tab');
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem('fixture-minimum-similarity'))).toBe('0.92');
  await page.reload();
  await page.locator('#matching summary').click();
  await expect(similarity).toHaveValue('0.92');
});

test('GPU extraction is preferred by default and a CPU override survives reload', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', extractionGpu: { device, packageAvailable: true } });
  await page.goto('/settings');
  const settings = page.getByRole('link', { name: 'Recommendation System' });
  await settings.click();
  await page.locator('#resources summary').click();
  const gpu = page.getByRole('checkbox', { name: 'Use GPU for extraction' });
  await expect(gpu).toHaveAccessibleDescription(/compatible GPU backends/);
  await expect(gpu).not.toHaveAccessibleDescription(new RegExp(device));
  await expect(gpu).toBeChecked();
  await gpu.click();
  await expect(gpu).not.toBeChecked();

  await page.reload();
  await page.locator('#resources summary').click();
  await expect(gpu).not.toBeChecked();
  await gpu.click();
  await expect(gpu).toBeChecked();
});

test('the preference remains editable when the GPU model is unavailable', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', extractionGpu: { device, packageAvailable: false } });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  await page.locator('#resources summary').click();
  const gpu = page.getByRole('checkbox', { name: 'Use GPU for extraction' });
  await expect(gpu).toBeEnabled();
  await expect(gpu).toHaveAccessibleDescription(/uses the CPU/);
  await gpu.click();
  await expect(gpu).not.toBeChecked();
});

test('CPU extraction remains available without a detected GPU', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  await expect(page.getByRole('switch', { name: 'Enable Audio Extraction' })).toBeEnabled();
  await page.locator('#resources summary').click();
  await expect(page.getByRole('checkbox', { name: 'Use GPU for extraction' }))
    .toHaveAccessibleDescription(/uses the CPU/);
  await page.getByRole('switch', { name: 'Enable Audio Extraction' }).click();
  const requirements = page.getByRole('dialog', { name: 'Audio analysis requirements' });
  await expect(requirements).toContainText('4 GB of VRAM');
  await expect(requirements.getByRole('table')).toHaveCount(0);
  await expect(requirements.getByRole('button', { name: 'Close dialog' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(requirements).toHaveCount(0);
  await expect(page.getByRole('switch', { name: 'Enable Audio Extraction' })).not.toBeChecked();
});

test('an extraction can be cancelled during cooldown and manually restarted after it expires', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'ready'));
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  const run = page.getByRole('button', { name: 'Run now' });
  const cancel = page.getByRole('button', { name: 'Cancel current run' });
  await page.locator('#resources summary').click();
  const benchmark = page.getByRole('button', { name: 'Benchmark Concurrent Chunks' });
  const worker = page.getByRole('status', { name: 'Extraction worker' });
  await expect(page.getByRole('switch', { name: 'Enable Audio Extraction' })).not.toBeChecked();
  await expect(worker).toContainText('Automatic extraction is off');
  await expect(run).toBeEnabled();
  await run.click();
  await expect(cancel).toBeEnabled();
  await expect(benchmark).toBeDisabled();
  await expect(run).toHaveCount(0);
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'cooldown'));
  await expect(worker).toContainText('Resumes after');
  await cancel.click();
  await expect(worker).toContainText('Cooldown ends at');
  await expect(cancel).toHaveCount(0);
  await expect(run).toBeDisabled();
  await expect(benchmark).toBeDisabled();
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'ready'));
  await expect(run).toBeEnabled();
  await expect(benchmark).toBeEnabled();
});

test('shows expiry for retained extractions and deletes one or all with confirmation', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  const expires = Date.UTC(2027, 0, 3, 11, 0);
  await page.evaluate((expires) => {
    sessionStorage.setItem('fixture-retained-extractions', JSON.stringify([
      { id: 'track000001', title: 'First cached track', artist: 'First artist', expires },
      { id: 'track000002', title: 'Second cached track', artist: '', expires },
      { id: 'track000003', title: 'Third cached track', artist: 'Third artist', expires },
    ]));
  }, expires);
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  await page.locator('#retained summary').click();
  const list = page.getByRole('region', { name: 'Extractions outside Collections' });
  await expect(list.locator('time').first()).toHaveAttribute('datetime', new Date(expires).toISOString());
  await list.getByRole('button', { name: 'Load more extractions' }).click();
  await expect(list.getByText('Third cached track')).toBeVisible();
  const remove = list.getByRole('button', { name: 'Delete extraction for First cached track' });
  const confirmation = page.getByRole('alertdialog');
  await remove.click();
  await confirmation.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(remove).toBeVisible();
  await remove.click();
  await confirmation.getByRole('button', { name: 'Delete extractions' }).click();
  await expect(remove).toHaveCount(0);
  await expect(list.getByText('Third cached track')).toBeVisible();
  await list.getByRole('button', { name: 'Delete all' }).click();
  await confirmation.getByRole('button', { name: 'Delete extractions' }).click();
  await expect(list.getByText('No saved extractions outside Collections.')).toBeVisible();
});

test('MERT installation survives leaving recommendation settings', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'missing'));
  await page.getByRole('link', { name: 'Recommendation System' }).click();
  await page.getByRole('button', { name: 'Download MERT (864 MB)' }).click();
  await expect(page.getByRole('button', { name: 'Downloading MERT…' })).toBeDisabled();
  await page.goBack();
  await page.goForward();
  await expect(page.getByText('MERT is installed.')).toBeVisible();
});
