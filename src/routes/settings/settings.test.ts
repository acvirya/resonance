import { afterEach, expect, it } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import Settings from './+page.svelte';
import { player } from '$lib/playback/player.svelte';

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
