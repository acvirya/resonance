import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('prepares just one next source near the end, cancels queue edits, and reuses the winner', async ({
  page,
}) => {
  await installTauriFixture(page, {
    trackCount: 3,
    playbackDurations: { '00000000002': 30 },
  });
  await page.addInitScript(() => {
    const tracks: HTMLAudioElement[] = [];
    Object.assign(window, { preparedAudio: tracks });
    window.Audio = class extends Audio {
      constructor(src?: string) {
        super(src);
        if (src?.endsWith('fixture-00000000002.wav')) tracks.push(this);
      }
    };
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  for (const name of ['Song 00001', 'Song 00002']) {
    await page.getByRole('button', { name: `Actions for ${name}`, exact: true }).click();
    await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  }
  const calls = (command: string) =>
    page.evaluate(
      (command) => (window as any).__calls.filter((call: any) => call.command === command),
      command,
    );
  expect(await calls('prepare_stream')).toHaveLength(0);
  const seek = page.locator('footer input[type="range"]').first();
  await seek.fill('15');
  await seek.dispatchEvent('change');
  await expect.poll(async () => (await calls('prepare_stream')).length).toBe(1);
  expect((await calls('prepare_stream'))[0].args.youtubeId).toBe('00000000001');
  await page.getByRole('button', { name: 'Actions for Song 00002', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Next', exact: true }).click();
  await expect.poll(async () => (await calls('cancel_prepared_stream')).length).toBeGreaterThan(0);
  await expect.poll(async () => (await calls('prepare_stream')).length).toBe(2);
  expect((await calls('prepare_stream'))[1].args.youtubeId).toBe('00000000002');
  const decoder = () => page.evaluate(() => {
    const audio = (window as Window & { preparedAudio?: HTMLAudioElement[] }).preparedAudio ?? [];
    return { count: audio.length, ready: audio[0]?.readyState >= 3, paused: audio[0]?.paused };
  });
  await expect.poll(decoder).toEqual({ count: 1, ready: true, paused: true });
  const resolutions = (await calls('resolve_stream')).length;
  await page.locator('footer').getByRole('button', { name: 'Next', exact: true }).click();
  await expect.poll(async () => (await calls('consume_prepared_stream')).length).toBe(1);
  await expect.poll(decoder).toEqual({ count: 1, ready: true, paused: false });
  expect((await calls('resolve_stream')).length).toBe(resolutions);
});
