import { afterEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import Settings from '$lib/components/settings/GeneralSettings.svelte';
import { player } from '$lib/playback/player.svelte';
import SettingBoolean from '$lib/components/settings/SettingBoolean.svelte';

afterEach(() => player.setVolume(80));

it('changes playback volume directly and reflects changes from the player', async () => {
  player.setVolume(80);
  render(Settings);
  const slider = screen.getByRole('slider', { name: 'Playback volume' });
  await fireEvent.input(slider, { target: { value: '35' } });
  expect(player.volume).toBe(35);
  expect(screen.getByText('35%', { selector: 'output' })).toBeVisible();
  player.setVolume(0);
  await waitFor(() => expect(slider).toHaveValue('0'));
  expect(screen.getByText('0%', { selector: 'output' })).toBeVisible();
});

it.each(['switch', 'checkbox'] as const)('describes a %s and accepts clicks on its label', async (kind) => {
  const onchange = vi.fn((event: Event) => (event.currentTarget as HTMLInputElement).checked);
  const view = render(SettingBoolean, { kind, label: 'Example setting', description: 'Explains the setting.', checked: false, onchange });
  const control = screen.getByRole(kind, { name: 'Example setting' });
  expect(control).toHaveAccessibleDescription('Explains the setting.');
  expect(control).not.toBeChecked();
  await fireEvent.click(screen.getByText('Example setting'));
  expect(onchange).toHaveReturnedWith(true);
  await view.rerender({ checked: true, disabled: true });
  expect(control).toBeChecked();
  expect(control).toBeDisabled();
  await fireEvent.click(screen.getByText('Example setting'));
  expect(onchange).toHaveBeenCalledTimes(1);
});
