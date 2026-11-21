import { expect, test } from '@playwright/test';
import { installTauriFixture } from './tauri';

test('shows a scheduled provider retry on the existing queue job', async ({ page }) => {
  const retryAt = Date.now() + 60_000;
  await installTauriFixture(page, { metadataRetryAt: retryAt });
  await page.goto('/collections?tab=metadata');
  const notice = page.getByText(/Extraction will retry automatically after/);
  await expect(notice).toBeVisible();
  await expect(notice.locator('time')).toHaveAttribute('datetime', new Date(retryAt).toISOString());
  await expect(page.getByText(/Waiting to retry/)).toHaveCount(1);
  await expect(page.getByText('OpenRouter rate limit')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Resume queue' })).toHaveCount(0);
});

for (const metadataLegacy of [false, true]) {
  test(`refreshes a ${metadataLegacy ? 'legacy' : 'current'} pending suggestion in place`, async ({
    page,
  }) => {
    await installTauriFixture(page, { metadataReady: true, metadataLegacy });
    await page.goto('/collections?tab=metadata&filter=confirmation');
    await page.getByText('Review suggested metadata').click();
    await expect(page.getByText(/older recording checks/)).toHaveCount(metadataLegacy ? 1 : 0);
    await page.getByRole('button', { name: 'Extract again' }).click();
    await expect(page.getByText(/older recording checks/)).toHaveCount(0);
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
}

test('saves keys without retaining them in the WebView and reviews an explicit AI overwrite', async ({
  page,
}) => {
  await installTauriFixture(page);
  await page.goto('/settings');
  const settings = page.getByRole('region', { name: 'AI metadata' });
  const auto = settings.getByRole('checkbox', { name: /auto-extract metadata/i });
  await expect(auto).not.toBeChecked();
  {
    const input = settings.getByLabel('OpenRouter API key');
    await expect(input).toHaveAttribute('type', 'password');
    await input.fill('synthetic-credential-only');
    await settings.getByRole('button', { name: 'Save OpenRouter key' }).click();
    await expect(input).toHaveValue('');
    await expect(settings.getByRole('button', { name: 'Remove OpenRouter key' })).toBeEnabled();
  }
  await auto.check();
  await expect(auto).toBeChecked();
  expect(
    await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage })),
  ).not.toContain('synthetic-credential-only');

  // Follow the normal track action after the fixture catalogue loads.
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Collections', exact: true }).click();
  const row = page.getByRole('row', { name: 'Play YouTube Fixture', exact: true });
  await row.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Edit Metadata' }).click();
  const editor = page.getByRole('dialog', { name: 'Edit Metadata' });
  await editor.getByRole('button', { name: 'Extract with AI' }).click();
  await expect(editor.getByText(/dapat mengganti judul, artis, dan deskripsi/)).toBeVisible();
  await editor.getByRole('button', { name: 'Queue AI extraction' }).click();
  await expect(editor).not.toBeVisible();
  await expect(row).toBeVisible();

  await page.getByRole('link', { name: 'Metadata Manager' }).click();
  await expect(page.getByRole('button', { name: 'Reasoning effort' })).toHaveText('Low');
  await expect(page.getByText('$0.12', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Reasoning effort' }).click();
  await page.getByRole('option', { name: 'Medium' }).click();
  await page.getByRole('button', { name: 'Save model' }).click();
  await expect(page.getByRole('button', { name: 'Save model' })).toBeDisabled();
  await page.getByRole('button', { name: 'Need Confirmation' }).click();
  const search = page.getByRole('searchbox', { name: 'Search metadata tracks' });
  await search.fill('unmatched');
  await expect(page.getByText('No matching tracks.')).toBeVisible();
  await search.fill('fixture');
  await page.getByText('Review suggested metadata').click();
  await expect(page.getByText('Recording matched', { exact: true })).toBeVisible();
  await expect(page.getByLabel('Title', { exact: true })).toHaveValue('Canonical fixture title');
  await expect(page.getByLabel('Title', { exact: true })).toHaveAccessibleDescription(
    'Verified [1]',
  );
  await expect(page.getByLabel('Release year')).toHaveAccessibleDescription('Tentative [1]');
  await expect(page.getByLabel('Release title', { exact: true })).toHaveAccessibleDescription(
    'No evidence',
  );
  await page.getByLabel('Title', { exact: true }).fill('Reviewed fixture title');
  await page.getByText('Evidence by value').click();
  await expect(page.getByText('Fixture performer (vocal)', { exact: false })).toBeVisible();
  await expect(page.getByText('Fixture performer alias', { exact: false })).toBeVisible();
  await expect(page.getByText('Verified [1] · Incomplete evidence', { exact: true })).toBeVisible();
  await expect(page.getByText('Exact recording', { exact: false })).toBeVisible();
  await page.getByLabel('Release type').selectOption({ label: 'EP' });
  await page.getByLabel('Release year').fill('2022');
  await page.getByRole('button', { name: 'Replace all edits' }).click();
  await expect(page.getByText('No matching tracks.')).toBeVisible();
  await page.getByRole('button', { name: 'Extracted', exact: true }).click();
  await expect(page.getByText('Reviewed fixture title', { exact: true })).toBeVisible();

  await page.getByRole('button', { name: 'Usage History' }).click();
  await expect(page.getByText('OpenRouter cost reported')).toBeVisible();
  await expect(page.getByText('$0.00018', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'YouTube Fixture', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'YouTube Fixture', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'All tracks' }).click();
  await expect(page.getByRole('button', { name: 'YouTube Fixture', exact: true })).toBeVisible();
  await page.getByRole('link', { name: 'All Collections' }).click();
  await expect(
    page.getByRole('row', { name: 'Play Reviewed fixture title', exact: true }),
  ).toBeVisible();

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
        edits: { title: 'Reviewed fixture title', releaseType: 'ep', releaseYear: 2022 },
      },
    },
  ]);
});

test('reviews titles extracted from one video and uses the saved fallback language', async ({
  page,
}) => {
  await installTauriFixture(page, { metadataReady: true, metadataVideoOnly: true });
  await page.goto('/collections?tab=metadata&filter=confirmation');
  await page.getByText('Review suggested metadata').click();
  await expect(page.getByText('Source video', { exact: true })).toBeVisible();
  await expect(page.getByLabel('Release title')).toHaveCount(0);
  await expect(page.getByLabel('Language 2')).toHaveValue('English');
  await page.getByRole('textbox', { name: 'Title 2', exact: true }).fill('Localized fixture title');
  await page.getByLabel('Context description').fill('Reviewed description.');
  await page.getByRole('button', { name: 'Apply suggestion' }).click();
  await expect(page.getByText('There are no suggestions to review.')).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByLabel('Bahasa pilihan').fill('Latin');
  await page.getByLabel('Bahasa pilihan').press('Tab');
  await page.getByRole('link', { name: 'Library', exact: true }).click();
  await page.getByRole('link', { name: 'Collections', exact: true }).click();
  await page.getByRole('link', { name: 'All Collections' }).click();
  const row = page.getByRole('row', { name: 'Play Localized fixture title', exact: true });
  const playerTitle = page
    .getByRole('contentinfo', { name: 'Music player' })
    .getByRole('heading', { name: 'Localized fixture title' });
  await expect(row).toBeVisible();
  await row.click();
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
    await installTauriFixture(page);
    await page.goto('/collections?tab=metadata');
    const main = page.getByRole('main');
    await expect(main.getByRole('region', { name: 'Extraction model' })).toBeVisible();
    await expect(main.getByRole('button', { name: 'Refresh prices' })).toBeEnabled();
    await expect(main.getByRole('searchbox', { name: 'Search metadata tracks' })).toBeVisible();
    expect(await main.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await main.evaluate((el) => el.clientWidth),
    );
    await main.getByRole('button', { name: 'Usage History' }).click();
    await expect(main.getByText('No extraction requests recorded.')).toBeVisible();
    expect(await main.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await main.evaluate((el) => el.clientWidth),
    );
    await page.getByRole('link', { name: 'All Collections' }).click();
    await page
      .getByRole('row', { name: 'Play YouTube Fixture', exact: true })
      .click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Edit Metadata' }).click();
    const editor = page.getByRole('dialog', { name: 'Edit Metadata' });
    await expect(editor.getByLabel('Title', { exact: true })).toBeVisible();
    expect(await editor.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await editor.evaluate((el) => el.clientWidth),
    );
    await page.keyboard.press('Escape');
    await page.goto('/settings');
    const settings = main.getByRole('region', { name: 'AI metadata' });
    await expect(settings.getByLabel('OpenRouter API key')).toBeVisible();
    expect(await main.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await main.evaluate((el) => el.clientWidth),
    );
  });
}
