import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('switching metadata categories keeps the visible list position', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', metadataListCount: 1500 });
  await page.goto('/settings/metadata?filter=confirmation');
  const main = page.locator('main');
  await expect(page.getByRole('list', { name: 'Need Confirmation tracks' })).toBeVisible();
  const chip = page.getByRole('button', { name: 'Extracted', exact: true });
  await chip.evaluate((node) => node.scrollIntoView({ block: 'center' }));
  const before = await main.evaluate((node) => node.scrollTop);
  expect(before).toBeGreaterThan(0);
  await chip.click();
  await expect(page.getByRole('list', { name: 'Extracted tracks' })).toBeVisible();
  expect(await main.evaluate((node) => node.scrollTop)).toBeCloseTo(before, 0);
});

test('keyboard jumps keep the focused review below the sticky page header', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', metadataListCount: 1500 });
  await page.goto('/settings/metadata?filter=confirmation');
  const reviews = page.getByRole('list', { name: 'Need Confirmation tracks' });
  const first = reviews.locator('[data-virtual-index="0"]');
  const action = first.getByRole('button', { name: 'Review suggested metadata' });
  await action.focus();
  await page.keyboard.press('End');
  await expect(reviews.locator('[data-virtual-index="1499"] [data-row-focus]')).toBeFocused();
  await page.keyboard.press('Home');
  await expect(action).toBeFocused();
  const header = await page.locator('main .page-header').boundingBox();
  expect((await first.boundingBox())!.y).toBeGreaterThanOrEqual(header!.y + header!.height - 1);
});

test('jumps through metadata review and usage ranges without loading the intervening pages', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows', metadataListCount: 1510 });
  await page.goto('/settings/metadata?filter=confirmation');
  const main = page.locator('main');
  const reviews = page.getByRole('list', { name: 'Need Confirmation tracks' });
  await expect(reviews.getByText('Review request 0', { exact: true })).toBeVisible();
  await main.evaluate((node) => {
    node.scrollTop = node.scrollHeight;
  });
  const last = reviews.getByRole('listitem').filter({ hasText: 'Review request 1509' });
  await expect(last).toBeInViewport();
  expect(await reviews.getByRole('listitem').count()).toBeLessThan(30);
  await last.getByRole('button', { name: 'Review suggested metadata' }).click();
  await expect(page.getByRole('dialog', { name: 'Review suggested metadata' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Review suggested metadata' })).toHaveCount(0);
  await expect(last).toBeInViewport();

  await last.getByRole('button', { name: 'Track usage' }).click();
  const dialog = page.getByRole('dialog', { name: 'Track usage' });
  await expect(dialog).toBeVisible();
  const usage = page.getByRole('list', { name: 'Extraction requests' });
  await expect(usage.getByText('Usage request 0', { exact: true })).toBeVisible();
  await usage.evaluate((node) => {
    node.scrollTop = node.scrollHeight;
  });
  await expect(usage.getByText('Usage request 1509', { exact: true })).toBeInViewport();
  expect(await usage.getByRole('listitem').count()).toBeLessThan(30);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(last).toBeInViewport();

  const offsets = await page.evaluate(() => {
    const { __calls } = window as unknown as {
      __calls: { command: string; args: { offset: number } }[];
    };
    return Object.fromEntries(
      ['metadata_jobs', 'metadata_usage'].map((command) => [
        command,
        __calls.filter((call) => call.command === command).map((call) => call.args.offset),
      ]),
    );
  });
  for (const pages of Object.values(offsets)) {
    expect(pages).toEqual(expect.arrayContaining([0, 1500]));
    expect(pages.filter((offset) => ![0, 30, 1470, 1500].includes(offset))).toEqual([]);
  }
});

test('shows a scheduled provider retry on the existing queue job', async ({ page }) => {
  const retryAt = Date.now() + 60_000;
  await installTauriFixture(page, { platform: 'windows', metadataRetryAt: retryAt });
  await page.goto('/settings/metadata');
  const notice = page.getByText(/Extraction will retry automatically after/);
  await expect(notice).toBeVisible();
  await expect(notice.locator('time')).toHaveAttribute('datetime', new Date(retryAt).toISOString());
  await expect(page.getByText(/Waiting to retry/)).toHaveCount(1);
  await expect(page.getByText('The OpenRouter rate limit was reached')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Resume queue' })).toHaveCount(0);
});

test('retries a pending suggestion in place', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', metadataReady: true });
  await page.goto('/settings/metadata?filter=confirmation');
  await page.getByText('Review suggested metadata').click();
  await page.getByRole('button', { name: 'Extract again' }).click();
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls.filter(
          ({ command }) => command === 'metadata_enqueue',
        ),
      ),
    )
    .toEqual([
      { command: 'metadata_enqueue', args: { youtubeId: 'fixture0001', replaceEdits: true } },
    ]);
});

test('removes a queued extraction through the queue action', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', metadataRetryAt: Date.now() + 60_000 });
  await page.goto('/settings/metadata');
  await page.getByRole('button', { name: 'Remove from queue' }).click();
  await expect(page.getByText('There are no jobs in the queue.')).toBeVisible();
  const writes = await page.evaluate(() =>
    (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls.filter(
      ({ command }) => command === 'metadata_remove_job' || command === 'metadata_dismiss',
    ),
  );
  expect(writes).toEqual([
    { command: 'metadata_remove_job', args: { youtubeId: 'fixture0001', token: 'test-token' } },
  ]);
});

test('persists the auto-confirm preference without enabling automatic extraction', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/metadata');
  await page.locator('#ai-metadata-settings summary').click();
  const autoConfirm = page.getByRole('switch', { name: 'Auto-confirm extracted metadata' });
  const autoExtract = page.getByRole('switch', { name: 'Auto-extract metadata' });
  await expect(autoConfirm).not.toBeChecked();
  await autoConfirm.click();
  await expect(autoConfirm).toBeChecked();
  await expect(autoExtract).not.toBeChecked();
  await page.reload();
  await page.locator('#ai-metadata-settings summary').click();
  await expect(autoConfirm).toBeChecked();
  await expect(autoExtract).not.toBeChecked();
  await autoConfirm.click();
  await expect(autoConfirm).not.toBeChecked();
});

test('clears queued jobs after confirmation and keeps a submitted extraction visible', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await installTauriFixture(page, { platform: 'windows', metadataRetryAt: Date.now() + 60_000, metadataBatch: true });
  await page.goto('/settings/metadata');
  const clear = page.getByRole('button', { name: 'Clear queue', exact: true });
  const modal = page.getByRole('alertdialog', { name: 'Clear metadata queue?' });
  await clear.click();
  await expect(modal).toContainText('Extractions in progress will continue');
  await modal.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(modal).toHaveCount(0);
  await expect(page.getByText(/Waiting to retry/)).toBeVisible();
  await clear.click();
  await modal.getByRole('button', { name: 'Clear queue' }).click();
  await expect(modal).toBeHidden();
  await expect(page.getByText(/Waiting for OpenRouter Batch/)).toBeVisible();
  await expect(clear).toBeDisabled();
});

test('confirms suggestions across search results and shows the updated track as extracted', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows', metadataReady: true });
  await page.goto('/settings/metadata?filter=confirmation');
  await page.getByRole('searchbox', { name: 'Search metadata tracks' }).fill('missing-title-test');
  await expect(page.getByText('No matching tracks.')).toBeVisible();
  await page.getByRole('button', { name: 'Confirm all', exact: true }).click();
  const modal = page.getByRole('alertdialog', { name: 'Confirm all AI metadata?' });
  await expect(modal).toContainText('may replace previous manual edits');
  await modal.getByRole('button', { name: 'Confirm all' }).click();
  await expect(modal).toBeHidden();
  await expect(page.getByRole('button', { name: 'Confirm all', exact: true })).toBeDisabled();
  await page.getByRole('button', { name: 'Extracted', exact: true }).click();
  await expect(page.getByText('Canonical fixture title', { exact: true })).toBeVisible();
});

test('retries the selected model after a failed save', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/metadata');
  const model = page.getByRole('button', { name: 'Choose extraction model' });
  await model.click();
  await page.evaluate(() => {
    const { __TAURI_INTERNALS__: api } = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown) => Promise<unknown> };
    };
    const invoke = api.invoke;
    api.invoke = async (command, args) => {
      if (command !== 'metadata_set_model') return invoke(command, args);
      api.invoke = invoke;
      throw new Error('Transient write error');
    };
  });
  await page.getByRole('searchbox', { name: 'Search OpenRouter models' }).fill('gpt-oss-20b');
  await page.getByRole('button', { name: /GPT OSS 20B/ }).click();
  const retry = page.getByRole('button', { name: 'Retry saving model' });
  await expect(retry).toBeVisible();
  await expect(model).toHaveText('GPT OSS 20B');
  await retry.click();
  await expect(retry).toBeHidden();
  await expect(page.getByText('Saving model settings…')).toBeHidden();
  await page.reload();
  await expect(model).toHaveText('GPT OSS 20B');
});

test('saves model, provider and valid reasoning automatically across tabs and reloads', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/metadata');
  const model = page.getByRole('button', { name: 'Choose extraction model' });
  await model.click();
  const modelSearch = page.getByRole('searchbox', { name: 'Search OpenRouter models' });
  await expect(modelSearch).toHaveAttribute('placeholder', 'Search models');
  await modelSearch.fill('gpt-oss-20b');
  await page.getByRole('button', { name: /GPT OSS 20B/ }).click();
  const provider = page.getByRole('button', { name: 'Provider', exact: true });
  await provider.click();
  await page.getByRole('option', { name: 'AkashML' }).click();
  const effort = page.getByRole('button', { name: 'Reasoning effort' });
  await effort.click();
  await expect(page.getByRole('option', { name: 'Off', exact: true })).toHaveCount(0);
  await page.getByRole('option', { name: 'Token budget' }).click();
  const budget = page.getByRole('spinbutton', { name: 'Reasoning token budget' });
  await budget.fill('5000');
  await budget.press('Tab');
  await expect(
    page.getByText('Enter a reasoning token budget within the supported range.'),
  ).toBeVisible();
  await budget.fill('2000');
  await page.getByRole('link', { name: 'Back to Settings' }).click();
  await page.getByRole('link', { name: 'Metadata Manager' }).click();
  await expect(budget).toHaveValue('2000');
  await page.reload();
  await expect(model).toHaveText('GPT OSS 20B');
  await expect(provider).toHaveText('AkashML');
  await expect(budget).toHaveValue('2000');
  await model.click();
  await page.getByRole('searchbox', { name: 'Search OpenRouter models' }).fill('plain-text:free');
  await page.getByRole('button', { name: /Plain Text/ }).click();
  await expect(page.getByText('$0.00', { exact: true })).toHaveCount(2);
  await expect(effort).toHaveCount(0);
  await expect(provider).toHaveText('Automatic (OpenRouter)');
  await page.getByRole('link', { name: 'Back to Settings' }).click();
  await page.getByRole('link', { name: 'Metadata Manager' }).click();
  await expect(model).toHaveText('Plain Text (free)');
});

test('shows the Batch wait and retention and protects a submitted job from duplicate retry', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows', metadataBatch: true });
  await page.goto('/settings/metadata');
  const model = page.getByRole('button', { name: 'Choose extraction model' });
  await model.click();
  await page.getByRole('searchbox', { name: 'Search OpenRouter models' }).fill(':batch');
  await page.getByRole('button', { name: /Plain Text/ }).click();
  await expect(page.getByText(/OpenRouter keeps Batch data for 30 days/)).toBeVisible();
  await expect(page.getByText('Saving model settings…')).toBeHidden();
  await expect(page.getByText(/Waiting for OpenRouter Batch/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Retry', exact: true })).toHaveCount(0);
});

test('keeps OpenAI connection modes and model catalogues separate across reloads', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/metadata');
  await page.locator('#ai-metadata-settings summary').click();
  const connection = page.getByRole('button', { name: 'OpenAI connection' });
  const key = page.getByLabel('OpenAI API key', { exact: true });
  await expect(key).toBeVisible();
  await connection.click();
  await page.getByRole('option', { name: 'ChatGPT sign-in' }).click();
  await expect(key).toHaveCount(0);
  await page.getByRole('button', { name: 'Continue with ChatGPT' }).click();
  const welcome = page.getByRole('alertdialog', { name: 'You’re using your ChatGPT plan' });
  await expect(welcome).toBeVisible();
  await welcome.getByRole('button', { name: 'Got it' }).click();
  await expect(page.getByText('Signed in as resonance@example.test')).toBeVisible();
  await page.reload();
  await page.locator('#ai-metadata-settings summary').click();
  await expect(connection).toHaveText('ChatGPT sign-in');
  await expect(key).toHaveCount(0);

  await page.goto('/settings/metadata');
  const model = page.getByRole('button', { name: 'Choose extraction model' });
  await model.click();
  const catalogue = page.getByRole('region', { name: 'Model catalogue' });
  await expect(catalogue.getByText('openrouter/z-ai/glm-5.3-flash')).toBeVisible();
  await catalogue.getByRole('button', { name: 'OpenAI', exact: true }).click();
  await expect(catalogue.getByText('openrouter/z-ai/glm-5.3-flash')).toHaveCount(0);
  await catalogue.getByRole('button', { name: /GPT-6.2 Sol/ }).click();
  await expect(model).toHaveAttribute('title', 'openai/openai/gpt-6.2-sol');
  await expect(page.getByText('Using ChatGPT plan')).toBeVisible();
  await expect(page.getByText(/USD per 1M tokens/)).toHaveCount(0);
  await page.reload();
  await expect(model).toHaveText('GPT-6.2 Sol');

  await page.goto('/settings/metadata');
  await page.locator('#ai-metadata-settings summary').click();
  await connection.click();
  await page.getByRole('option', { name: 'API key', exact: true }).click();
  await expect(key).toBeVisible();
  await expect(page.getByRole('button', { name: 'Disconnect ChatGPT' })).toHaveCount(0);
  await page.goto('/settings/metadata');
  await expect(model).toHaveText('Choose a model');
});

test('confirms both scan scopes and retains override when automatic extraction is paused', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/metadata');
  await page.locator('#ai-metadata-settings summary').click();
  const settings = page.getByRole('region', { name: 'AI metadata' });
  const auto = settings.getByRole('switch', { name: /auto-extract metadata/i });
  const override = settings.getByRole('checkbox', { name: /override youtube music metadata/i });
  const scan = page.getByRole('alertdialog', { name: 'Scan Collections for metadata?' });
  const enable = scan.getByRole('button', { name: 'Enable and scan' });
  const cancel = scan.getByRole('button', { name: 'Cancel', exact: true });

  await auto.click();
  await expect(scan).toContainText('missing a music title or artist');
  await expect(scan).toContainText('Eligible tracks removed from the queue can be queued again.');
  await expect(cancel).toBeFocused();
  const titleBar = await page.getByRole('banner', { name: 'Title bar' }).boundingBox();
  const backdrop = await page.getByRole('button', { name: 'Cancel dialog' }).boundingBox();
  expect(backdrop?.y).toBe(titleBar!.y + titleBar!.height);
  await page.keyboard.press('Escape');
  await expect(auto).not.toBeChecked();
  await auto.click();
  await enable.click();
  await expect(auto).toBeChecked();

  await override.click();
  await expect(scan).toContainText('already have a YouTube Music title and artist');
  await cancel.click();
  await expect(override).not.toBeChecked();
  await override.click();
  await enable.click();
  await expect(override).toBeChecked();
  await auto.click();
  await expect(auto).not.toBeChecked();
  await expect(override).toBeChecked();
  await expect(override).toBeDisabled();
  await auto.click();
  await expect(scan).toContainText('already have a YouTube Music title and artist');
  await enable.click();
  await expect(auto).toBeChecked();
  await expect(override).toBeChecked();
  const writes = await page.evaluate(() =>
    (window as unknown as { __calls: { command: string; args: unknown }[] }).__calls
      .filter(({ command }) => command === 'metadata_set_auto')
      .map(({ args }) => args),
  );
  expect(writes).toEqual([
    { enabled: true },
    { overrideYoutubeMusic: true },
    { enabled: false },
    { enabled: true },
  ]);
});

test('saves keys without retaining them in the WebView and reviews an explicit AI overwrite', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings/metadata');
  await page.locator('#ai-metadata-settings summary').click();
  const settings = page.getByRole('region', { name: 'AI metadata' });
  const auto = settings.getByRole('switch', { name: /auto-extract metadata/i });
  const override = settings.getByRole('checkbox', { name: /override youtube music metadata/i });
  await expect(auto).not.toBeChecked();
  await expect(override).toBeDisabled();
  {
    const input = settings.getByLabel('OpenRouter API key');
    await expect(input).toHaveAttribute('type', 'password');
    await input.fill('synthetic-credential-only');
    await settings.getByRole('button', { name: 'Save OpenRouter key' }).click();
    await expect(input).toHaveValue('');
    await expect(settings.getByRole('button', { name: 'Remove OpenRouter key' })).toBeEnabled();
  }
  const scan = page.getByRole('alertdialog', { name: 'Scan Collections for metadata?' });
  await auto.click();
  await scan.getByRole('button', { name: 'Enable and scan' }).click();
  await expect(auto).toBeChecked();
  await expect(override).not.toBeChecked();
  await override.click();
  await scan.getByRole('button', { name: 'Enable and scan' }).click();
  await expect(override).toBeChecked();
  await expect(auto).toBeChecked();
  expect(
    await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage })),
  ).not.toContain('synthetic-credential-only');
  await page.reload();
  await page.locator('#ai-metadata-settings summary').click();
  await expect(auto).toBeChecked();
  await expect(override).toBeChecked();

  // Follow the normal track action after the fixture catalogue loads.
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Collections', exact: true }).click();
  const row = page.getByRole('row', { name: 'Play YouTube Fixture', exact: true });
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  const editor = page.getByRole('dialog', { name: 'Edit Metadata' });
  await editor.getByLabel('Album', { exact: true }).fill('My album');
  await editor.getByRole('button', { name: 'Save metadata' }).click();
  await expect(editor).not.toBeVisible();
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  await expect(editor.getByLabel('Album', { exact: true })).toHaveValue('My album');
  await editor.getByRole('button', { name: 'Extract with AI' }).click();
  await expect(
    editor.getByText(/can replace edited titles, artists, and\s+context descriptions/),
  ).toBeVisible();
  await editor.getByRole('button', { name: 'Queue AI extraction' }).click();
  await expect(editor).not.toBeVisible();
  await expect(row).toBeVisible();

  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'Metadata Manager' }).click();
  await expect(page.getByRole('button', { name: 'Reasoning effort' })).toHaveText('Low');
  await expect(page.getByText('$0.12', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Reasoning effort' }).click();
  await page.getByRole('option', { name: 'Medium' }).click();
  await expect(page.getByText('Saving model settings…')).toBeHidden();
  await page.getByRole('button', { name: 'Need Confirmation' }).click();
  const search = page.getByRole('searchbox', { name: 'Search metadata tracks' });
  await search.fill('unmatched');
  await expect(page.getByText('No matching tracks.')).toBeVisible();
  await search.fill('fixture');
  await page.getByText('Review suggested metadata').click();
  await expect(page.getByLabel('Title', { exact: true })).toHaveValue('Canonical fixture title');
  await expect(page.getByLabel('Artist', { exact: true })).toHaveValue('Fixture performer');
  await expect(page.getByLabel('Release year')).toHaveCount(0);
  await page.getByLabel('Title', { exact: true }).fill('Reviewed fixture title');
  await page.getByRole('button', { name: 'Apply suggestion' }).click();
  await expect(page.getByText('No matching tracks.')).toBeVisible();
  await page.getByRole('button', { name: 'Extracted', exact: true }).click();
  await expect(page.getByText('Reviewed fixture title', { exact: true })).toBeVisible();

  await expect(page.getByRole('button', { name: 'Usage History' })).toHaveCount(0);
  await page.getByRole('button', { name: 'View extracted metadata' }).click();
  const extracted = page.getByRole('dialog', { name: 'Extracted metadata' });
  await expect(extracted).toContainText('Reviewed fixture title');
  await extracted.getByRole('button', { name: 'Close dialog' }).click();
  await page.getByRole('button', { name: 'Track usage' }).click();
  await expect(page.getByText('Reported cost')).toBeVisible();
  await expect(page.getByRole('definition').filter({ hasText: '$0.00018' })).toBeVisible();
  await page.keyboard.press('Escape');
  const remove = page.getByRole('button', { name: 'Delete extracted metadata history' });
  await remove.click();
  const confirmation = page.getByRole('alertdialog', { name: 'Delete extracted metadata history?' });
  await confirmation.getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByRole('button', { name: 'Track usage' })).toBeVisible();
  await remove.click();
  await confirmation.getByRole('button', { name: 'Delete history' }).click();
  await expect(page.getByRole('list', { name: 'Extracted tracks' })).toHaveCount(0);
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Collections', exact: true }).click();
  await expect(
    page.getByRole('row', { name: 'Play Reviewed fixture title', exact: true }),
  ).toBeVisible();
  await page
    .getByRole('row', { name: 'Play Reviewed fixture title', exact: true })
    .click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Track details' }).click();
  await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
  await expect(editor.getByLabel('Title', { exact: true })).toHaveValue('Reviewed fixture title');
  await expect(editor.getByLabel('Title 2', { exact: true })).toHaveValue('English fixture title');
  await expect(editor.getByLabel('Title 3', { exact: true })).toHaveCount(0);
  await expect(editor.getByLabel('Album', { exact: true })).toHaveValue('My album');
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();

  const relevant = await page.evaluate(() => {
    const { __calls } = window as unknown as { __calls: { command: string; args: unknown }[] };
    return __calls.filter(({ command }) =>
      ['metadata_enqueue', 'metadata_approve'].includes(command),
    );
  });
  expect(relevant).toEqual([
    { command: 'metadata_enqueue', args: { youtubeId: 'fixture0001', replaceEdits: true } },
    {
      command: 'metadata_approve',
      args: {
        youtubeId: 'fixture0001',
        token: 'test-token',
        replaceEdits: true,
        edits: {
          titles: [
            { name: 'Reviewed fixture title', textLanguage: 'Japanese' },
            { name: 'English fixture title', textLanguage: 'English' },
          ],
        },
      },
    },
  ]);
});

test('reviews titles extracted from one video and uses the saved fallback language', async ({
  page,
}) => {
  await installTauriFixture(page, { platform: 'windows', metadataReady: true, additionalTitleLanguages: ['Latin', 'latin'] });
  await page.goto('/settings/metadata?filter=confirmation');
  await page.getByText('Review suggested metadata').click();
  await expect(page.getByLabel('Release title')).toHaveCount(0);
  await expect(page.getByLabel('Language 2')).toHaveValue('English');
  await page.getByRole('textbox', { name: 'Title 2', exact: true }).fill('Localized fixture title');
  await page.getByLabel('Context description').fill('Reviewed description.');
  await page.getByRole('button', { name: 'Apply suggestion' }).click();
  await expect(page.getByText('There are no suggestions to review.')).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'General' }).click();
  await page.getByRole('button', { name: 'Preferred language' }).click();
  await expect(page.getByRole('option', { name: 'Latin' })).toHaveCount(1);
  await page.getByRole('option', { name: 'Latin' }).click();
  await page.getByRole('button', { name: 'Fallback language' }).click();
  await page.getByRole('option', { name: 'English' }).click();
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Collections', exact: true }).click();
  const row = page.getByRole('row', { name: 'Play Localized fixture title', exact: true });
  const playerTitle = page
    .getByRole('contentinfo', { name: 'Music player' })
    .getByRole('heading', { name: 'Localized fixture title' });
  await expect(row).toBeVisible();
  await row.dblclick();
  await expect(playerTitle).toBeVisible();
  await page.reload();
  await expect(
    page.getByRole('row', { name: /^(Play|Pause) Localized fixture title$/ }),
  ).toBeVisible();
  await expect(playerTitle).toBeVisible();
});

for (const width of [320, 375, 768, 1024, 1920]) {
  test(`AI metadata controls fit the main pane at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await installTauriFixture(page, { platform: 'windows' });
    await page.goto('/settings/metadata');
    const main = page.getByRole('main');
    await expect(main.getByRole('region', { name: 'Extraction model' })).toBeVisible();
    await expect(main.getByRole('button', { name: 'Refresh catalogue' })).toBeEnabled();
    await expect(main.getByRole('searchbox', { name: 'Search metadata tracks' })).toBeVisible();
    expect(await main.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await main.evaluate((el) => el.clientWidth),
    );
    await main.getByRole('button', { name: 'Delete extracted metadata history' }).click();
    const history = page.getByRole('alertdialog', { name: 'Delete extracted metadata history?' });
    await expect(history).toBeVisible();
    await history.getByRole('button', { name: 'Cancel' }).click();
    expect(await main.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await main.evaluate((el) => el.clientWidth),
    );
    await page.goto('/collections');
    await page
      .getByRole('row', { name: 'Play YouTube Fixture', exact: true })
      .click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Track details' }).click();
    await page.getByRole('button', { name: 'Edit metadata', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'Edit Metadata' });
    await expect(editor.getByLabel('Title', { exact: true })).toBeVisible();
    expect(await editor.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await editor.evaluate((el) => el.clientWidth),
    );
    await page.keyboard.press('Escape');
    await page.goto('/settings/metadata');
    await page.locator('#ai-metadata-settings summary').click();
    const settings = main.getByRole('region', { name: 'AI metadata' });
    await expect(settings.getByLabel('OpenRouter API key')).toBeVisible();
    expect(await main.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await main.evaluate((el) => el.clientWidth),
    );
  });
}

test('an old settings read cannot undo the displayed auto-confirm choice', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows' });
  await page.goto('/settings');
  await page.getByRole('link', { name: 'Metadata Manager', exact: true }).click();
  const expand = page.locator('#ai-metadata-settings summary');
  const toggle = page.getByRole('switch', { name: 'Auto-confirm extracted metadata' });
  await expand.click();
  await expect(toggle).toBeVisible();
  await page.goBack();
  await page.evaluate(() => {
    const app = window as any;
    const api = app.__TAURI_INTERNALS__;
    const invoke = api.invoke;
    let writing = false;
    const held = new Promise<void>((resolve) => { app.releaseSettings = resolve; });
    api.invoke = async (command: string, args: unknown) => {
      if (command === 'metadata_set_auto') writing = true;
      const result = await invoke(command, args);
      if (command === 'metadata_settings' && !writing) await held;
      return result;
    };
  });
  await page.goForward();
  await expand.click();
  await toggle.click();
  await expect(toggle).toBeChecked();
  await expect(toggle).toBeEnabled();
  await page.evaluate(() => (window as any).releaseSettings());
  await expect(toggle).toBeChecked();
});

test('bulk approval updates review counts even if refreshing the catalogue fails', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', metadataReady: true });
  await page.goto('/settings/metadata?filter=confirmation');
  const confirm = page.getByRole('button', { name: 'Confirm all', exact: true });
  await confirm.click();
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__;
    const invoke = api.invoke;
    api.invoke = (command: string, args: unknown) => {
      if (command !== 'playlist_catalogue') return invoke(command, args);
      api.invoke = invoke;
      return Promise.reject(new Error('Busy'));
    };
  });
  await page.getByRole('alertdialog').getByRole('button', { name: 'Confirm all' }).click();
  await expect(page.getByText(/Metadata saved. Could not refresh the catalogue/)).toBeVisible();
  await expect(page.getByRole('alertdialog')).toBeHidden();
  await expect(confirm).toBeDisabled();
});

test('retries failed extractions outside the current search and disables Retry all afterwards', async ({ page }) => {
  await installTauriFixture(page, { platform: 'windows', metadataFailed: true });
  await page.goto('/settings/metadata');
  const retry = page.getByRole('button', { name: 'Retry all', exact: true });
  const search = page.getByLabel('Search metadata tracks');
  await expect(retry).toBeEnabled();
  await search.fill('no matching tracks');
  await expect(page.getByRole('list', { name: 'Queue tracks' })).toHaveCount(0);
  await retry.click();
  await expect(retry).toBeDisabled();
  await search.clear();
  await expect(page.getByRole('list', { name: 'Queue tracks' })).toContainText('Queued');
  await expect(page.getByRole('button', { name: 'Clear queue', exact: true })).toBeEnabled();
});
