import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { invoke } from '@tauri-apps/api/core';
import { tick } from 'svelte';
import { expect, it, vi } from 'vitest';
import SubscriptionSettings from './SubscriptionSettings.svelte';
import { setSubscription, subscriptionStatus } from './subscriptions';

const filters = { minDuration: 10, maxDuration: 0 };
const channel = { channelId: 'abc', name: 'Example', subscribedAt: null };

it('waits for an earlier write before reading artist status, including after a failure', async () => {
  const write = Promise.withResolvers<void>();
  vi.mocked(invoke).mockReset().mockReturnValueOnce(write.promise).mockResolvedValueOnce(true);
  const failed = expect(setSubscription('abc', 'Example', false)).rejects.toThrow('Busy');
  const nextVisit = subscriptionStatus('abc');
  await Promise.resolve();
  expect(invoke).toHaveBeenCalledTimes(1);
  write.reject(new Error('Busy'));
  await failed;
  expect(await nextVisit).toBe(true);
});

it('ignores reads from a previous visit after editing filters and unsubscribing', async () => {
  const oldFilters = Promise.withResolvers<typeof filters>();
  const oldChannels = Promise.withResolvers<typeof channel[]>();
  vi.mocked(invoke).mockReset()
    .mockReturnValueOnce(oldFilters.promise)
    .mockReturnValueOnce(oldChannels.promise)
    .mockResolvedValueOnce(filters)
    .mockResolvedValueOnce([channel])
    .mockResolvedValueOnce(undefined);
  const first = render(SubscriptionSettings);
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  first.unmount();
  render(SubscriptionSettings);
  const input = await screen.findByLabelText(/Minimum duration/);
  await fireEvent.input(input, { target: { value: '45' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Unsubscribe from Example' }));
  await screen.findByText(/haven.t subscribed/);
  oldFilters.resolve(filters);
  oldChannels.resolve([channel]);
  await Promise.all([oldFilters.promise, oldChannels.promise]);
  await tick();
  expect(input).toHaveValue(45);
  expect(screen.queryByText('Example')).toBeNull();
});

it('shows a failed reload and allows retry instead of editing cached filters', async () => {
  vi.mocked(invoke).mockReset()
    .mockResolvedValueOnce(filters)
    .mockResolvedValueOnce([])
    .mockRejectedValueOnce(new Error('Filters unavailable'))
    .mockRejectedValueOnce(new Error('Channels unavailable'))
    .mockResolvedValueOnce(filters)
    .mockResolvedValueOnce([channel]);
  const first = render(SubscriptionSettings);
  await screen.findByLabelText(/Minimum duration/);
  first.unmount();
  render(SubscriptionSettings);
  await screen.findByText(/Filters unavailable/);
  expect(screen.queryByLabelText(/Minimum duration/)).toBeNull();
  await fireEvent.click(screen.getByText('Retry'));
  await fireEvent.click(screen.getByText('Retry loading channels'));
  expect(await screen.findByLabelText(/Minimum duration/)).toHaveValue(10);
  await screen.findByText('Example');
});
