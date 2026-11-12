import { expect, type Page } from '@playwright/test';

export async function switchPlayerMode(page: Page, mode: 'Mini player' | 'Full player') {
  await page.getByRole('button', { name: 'Resonance menu', exact: true }).click();
  await expect(page.getByRole('menuitem', { name: mode, exact: true })).toBeVisible();
  await page.getByRole('menuitem', { name: mode, exact: true }).click();
}
