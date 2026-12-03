import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

const device = 'NVIDIA GeForce RTX 4050 Laptop GPU';

test('GPU extraction is preferred by default and a CPU override survives reload', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', extractionGpu: { device, packageAvailable: true } });
  await page.goto('/settings');
  const settings = page.getByRole('button', { name: 'Recommendation System' });
  await settings.click();
  const gpu = page.getByRole('checkbox', { name: 'Use GPU for extraction' });
  await expect(gpu).toHaveAccessibleDescription(new RegExp(device));
  await expect(gpu).toBeChecked();
  await gpu.click();
  await expect(gpu).not.toBeChecked();

  await page.reload();
  await settings.click();
  await expect(gpu).not.toBeChecked();
  await gpu.click();
  await expect(gpu).toBeChecked();
});

test('the preference remains editable when the GPU model is unavailable', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', extractionGpu: { device, packageAvailable: false } });
  await page.goto('/settings');
  await page.getByRole('button', { name: 'Recommendation System' }).click();
  const gpu = page.getByRole('checkbox', { name: 'Use GPU for extraction' });
  await expect(gpu).toBeEnabled();
  await expect(gpu).toHaveAccessibleDescription(/requires the CUDA-enabled MERT package/);
  await gpu.click();
  await expect(gpu).not.toBeChecked();
});

test('CPU extraction remains available without a detected GPU', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.getByRole('button', { name: 'Recommendation System' }).click();
  await expect(page.getByRole('checkbox', { name: 'Enable Audio Extraction' })).toBeEnabled();
  await expect(page.getByRole('checkbox', { name: 'Use GPU for extraction' }))
    .toHaveAccessibleDescription(/Extraction uses the CPU on this device/);
});

test('an extraction can be cancelled during cooldown and manually restarted after it expires', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'ready'));
  await page.getByRole('button', { name: 'Recommendation System' }).click();
  const run = page.getByRole('button', { name: 'Run now' });
  const cancel = page.getByRole('button', { name: 'Cancel current run' });
  const benchmark = page.getByRole('button', { name: 'Benchmark Concurrent Chunks' });
  const worker = page.getByRole('status', { name: 'Extraction worker' });
  await expect(run).toBeDisabled();
  await page.getByRole('checkbox', { name: 'Enable Audio Extraction' }).click();
  await page.getByRole('button', { name: 'Enable extraction' }).click();
  await expect(run).toBeEnabled();
  await run.click();
  await expect(cancel).toBeEnabled();
  await expect(benchmark).toBeDisabled();
  await expect(run).toBeDisabled();
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'cooldown'));
  await expect(worker).toContainText('Resumes after');
  await cancel.click();
  await expect(worker).toContainText('Cooldown ends at');
  await expect(cancel).toBeDisabled();
  await expect(run).toBeDisabled();
  await expect(benchmark).toBeDisabled();
  await page.evaluate(() => sessionStorage.setItem('fixture-extraction-state', 'ready'));
  await expect(run).toBeEnabled();
  await expect(benchmark).toBeEnabled();
});
