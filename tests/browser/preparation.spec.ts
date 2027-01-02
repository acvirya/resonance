import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('Full prebuffer starts after cooldown and releases the initial reservation', async ({ page }) => {
  await installTauriFixture(page, {
    trackCount: 2,
    playbackDurations: { '00000000000': 60, '00000000001': 60 },
  });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'General' }).click();
  const mode = page.getByRole('switch', { name: 'Prebuffer' });
  await expect(mode).toBeChecked();
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  const requests = () => page.evaluate(() =>
    (window as any).__calls.filter((call: any) => call.command === 'prepare_stream').map((call: any) => call.args.youtubeId),
  );
  expect(await requests()).toEqual([]);
  const reservations = () => page.evaluate(() =>
    (window as any).__calls.filter((call: any) => call.command === 'reserve_youtube_stream').map((call: any) => call.args.seconds),
  );
  await expect.poll(reservations).toContain(30);
  await expect.poll(requests, { timeout: 16000 }).toEqual(['00000000001']);
  await expect.poll(async () => (await reservations()).at(-1)).toBe(0);
  const seek = page.locator('footer input[type="range"]').first();
  await seek.fill('35');
  await seek.dispatchEvent('change');
  await expect.poll(async () => (await reservations()).at(-1)).toBe(30);
  expect(await requests()).toEqual(['00000000001']);
  await page.goto('/settings');
  await page.getByRole('link', { name: 'General' }).click();
  await mode.click();
  await expect(mode).not.toBeChecked();
});

test('disabled prebuffer reserves only near the end and never prepares a source', async ({ page }) => {
  await installTauriFixture(page, {
    trackCount: 2,
    playbackDurations: { '00000000000': 60, '00000000001': 60 },
  });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'General' }).click();
  await page.getByRole('switch', { name: 'Prebuffer' }).click();
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  const calls = () => page.evaluate(() => (window as any).__calls.filter((call: any) =>
    call.command === 'prepare_stream' || call.command === 'reserve_youtube_stream' && call.args.seconds > 0
  ).map((call: any) => call.command));
  expect(await calls()).toEqual([]);
  const seek = page.locator('footer input[type="range"]').first();
  await seek.fill('35');
  await seek.dispatchEvent('change');
  await expect.poll(calls).toEqual(['reserve_youtube_stream']);
  await page.locator('footer').getByRole('button', { name: 'Next', exact: true }).click();
  await expect(page.locator('footer')).toContainText('Song 00001');
  expect(await calls()).not.toContain('prepare_stream');
});

test('does not prepare the current source again in repeat one', async ({ page }) => {
  await installTauriFixture(page, { trackCount: 1, playbackDurations: { fixture0001: 30 } });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play YouTube Fixture', exact: true }).click();
  const footer = page.locator('footer');
  await footer.getByRole('button', { name: 'Repeat off' }).click();
  await footer.getByRole('button', { name: 'Repeat queue' }).click();
  const seek = footer.locator('input[type="range"]').first();
  await seek.fill('22');
  await seek.dispatchEvent('change');
  await expect.poll(() => seek.inputValue(), { timeout: 9000 }).toMatch(/^2[89]/);
  const preparations = await page.evaluate(() =>
    (window as Window & { __calls?: { command: string }[] }).__calls!.filter(call => call.command === 'prepare_stream'),
  );
  expect(preparations).toHaveLength(0);
});

test('natural completion keeps the prepared decoder through the final timeupdate', async ({ page }) => {
  await installTauriFixture(page, {
    trackCount: 2,
    playbackDurations: { '00000000000': 30, '00000000001': 30 },
  });
  await page.goto('/collections');
  await page.getByRole('row', { name: 'Play Song 00000', exact: true }).click();
  await page.getByRole('button', { name: 'Actions for Song 00001', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Queue Last', exact: true }).click();
  const seek = page.locator('footer input[type="range"]').first();
  await seek.fill('16');
  await seek.dispatchEvent('change');
  const commands = () => page.evaluate(() =>
    (window as any).__calls.map((call: { command: string }) => call.command)
      .filter((command: string) => ['resolve_stream', 'prepare_stream', 'cancel_prepared_stream',
        'consume_prepared_stream'].includes(command)),
  );
  await expect.poll(commands, { timeout: 14000 }).toEqual(['resolve_stream', 'prepare_stream']);
  await expect(page.locator('footer')).toContainText('Song 00001', { timeout: 9000 });
  expect(await commands()).toEqual(['resolve_stream', 'prepare_stream', 'consume_prepared_stream']);
});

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
  await seek.fill('11');
  await seek.dispatchEvent('change');
  // The fixture is fully buffered, but entering the window cannot bypass cooldown.
  expect(await calls('prepare_stream')).toHaveLength(0);
  await expect.poll(async () => (await calls('prepare_stream')).length, { timeout: 14000 }).toBe(1);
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
