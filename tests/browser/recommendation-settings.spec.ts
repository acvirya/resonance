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
