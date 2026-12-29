import { expect, test, type Locator, type Page } from '@playwright/test';
import { installTauriFixture } from './tauri';

async function recordMotion(page: Page) {
  await page.addInitScript(() => {
    for (const event of ['introend', 'outroend']) {
      document.addEventListener(event, ({ target }) => {
        if (target instanceof HTMLElement && target.getAttribute('role') === 'dialog') {
          document.body.dataset.motion = event;
        }
      }, true);
    }
  });
}

async function checkMotion(page: Page, opener: Locator, dialog: Locator) {
  await opener.click();
  await expect(dialog).toBeVisible();
  await expect(page.locator('body')).toHaveAttribute('data-motion', 'introend');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('body')).toHaveAttribute('data-motion', 'outroend');
  await expect(opener).toBeFocused();
}

test('a Home mix animates both ways and returns focus to the card', async ({ page }) => {
  await recordMotion(page);
  await installTauriFixture(page, { trackCount: 6, localRecommendations: true, homeMixDelay: 25 });
  await page.goto('/');
  await checkMotion(page, page.getByRole('button', { name: /Pop Rock Mix/ }),
    page.getByRole('dialog', { name: 'Pop Rock Mix' }));
});

test('the side drawer animates both ways when its parent toggles it', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await recordMotion(page);
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/collections');
  await checkMotion(page, page.getByRole('button', { name: 'Toggle Queue' }),
    page.getByRole('dialog', { name: 'Playing tracks' }));
});
