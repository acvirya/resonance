import { expect, test } from '@playwright/test';
import { installAudioProbe } from '../../tools/windows/audio-probe.mjs';
import { installTauriFixture } from './tauri';

test('soak probe keeps only the current real browser audio after track replacement', async ({
  page,
}) => {
  await installTauriFixture(page, { trackCount: 4 });
  await page.goto('/collections');
  await page.evaluate(installAudioProbe);
  for (let index = 0; index < 4; index++) {
    await page
      .getByRole('row', { name: `Play Song ${String(index).padStart(5, '0')}`, exact: true })
      .click();
    await expect
      .poll(() =>
        page.evaluate(
          () =>
            (window as any).__audioEvents.filter((event: any) => event.name === 'playing').length,
        ),
      )
      .toBe(index + 1);
    await expect
      .poll(() =>
        page.evaluate(() => {
          (window as any).__pruneSoakAudio();
          const active = [...(window as any).__soakAudio] as HTMLAudioElement[];
          return active.length === 1 && !active[0].paused && !active[0].error;
        }),
      )
      .toBe(true);
  }
});
