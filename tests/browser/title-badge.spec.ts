import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';
import { expectTitleBadge } from './title-badge';
import { switchPlayerMode } from './player-mode';

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`title badges stay attached before and after truncation at ${width}px`, async ({
    page,
  }, testInfo) => {
    const titles = ['未だ、青い', '君の最推しにしてよ、その先の未来まで'.repeat(20)];
    await page.setViewportSize({ width, height: 800 });
    await installTauriFixture(page);
    await page.addInitScript((titles) => {
      localStorage.setItem(
        'resonance.v1.playlists',
        JSON.stringify([
          {
            id: 'badges',
            name: 'Badge layout',
            tracks: titles.map((title, i) => ({
              id: `youtube:badges0000${i}`,
              youtubeId: `badges0000${i}`,
              title,
              artist: 'An artist name wider than the short title',
              source: 'youtube',
              duration: 30,
            })),
          },
        ]),
      );
    }, titles);
    await page.goto('/playlists/badges');
    const list = page.getByRole('list', { name: 'Track list', exact: true });
    for (let i = 0; i < titles.length; i++) {
      const item = list.getByRole('listitem').filter({ hasText: titles[i] });
      await expectTitleBadge(
        item.getByRole('img', { name: 'In Collections', exact: true }),
        i === 1,
      );
      await item.getByRole('row').click();
      const footer = page.locator('footer');
      await expect(footer.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
      await footer.getByRole('button', { name: 'Pause', exact: true }).click();
      await expectTitleBadge(
        footer.getByRole('img', { name: 'In Collections', exact: true }),
        i === 1,
      );
      if (width < 768) {
        await footer.getByRole('button', { name: 'Open full player', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Now playing' });
        await expectTitleBadge(
          dialog.getByRole('img', { name: 'In Collections', exact: true }),
          i === 1,
        );
        await page.keyboard.press('Escape');
        await expect(dialog).toHaveCount(0);
      }
      if (i === 1) {
        await testInfo.attach(`title-badge-${width}`, {
          body: await page.screenshot({ path: testInfo.outputPath(`title-badge-${width}.png`) }),
          contentType: 'image/png',
        });
        if (width < 768)
          await footer.getByRole('button', { name: 'Open full player', exact: true }).click();
        await footer.getByRole('button', { name: 'Toggle Queue', exact: true }).click();
        await expectTitleBadge(
          page
            .getByRole('list', { name: 'Playing queue', exact: true })
            .getByRole('img', { name: 'In Collections', exact: true }),
          true,
        );
        await page.keyboard.press('Escape');
        if (width < 768) {
          await footer.getByRole('button', { name: 'Close full player', exact: true }).click();
          await expect(footer).toHaveCount(1);
          await expect(footer.getByRole('button', { name: 'Open full player' })).toBeVisible();
        }
        await item.getByRole('button', { name: `Actions for ${titles[i]}`, exact: true }).click();
        await page.getByRole('menuitem', { name: `Download ${titles[i]}`, exact: true }).click();
        await expectTitleBadge(
          item.getByRole('img', { name: 'Available offline', exact: true }),
          true,
        );
        await expectTitleBadge(
          footer.getByRole('img', { name: 'Available offline', exact: true }),
          true,
        );
        await switchPlayerMode(page, 'Mini player');
        await page.setViewportSize({ width: 320, height: 260 });
        await expectTitleBadge(
          footer.getByRole('img', { name: 'Available offline', exact: true }),
          true,
        );
      }
    }
  });
}
