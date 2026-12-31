import { invoke } from '@tauri-apps/api/core';

export interface Filters { minDuration: number; maxDuration: number }
export interface Channel { channelId: string; name: string; subscribedAt: number | null }

// Writes can outlive the artist or settings page that started them. A new
// visit reads the committed state even if a previous write was rejected.
let pending = Promise.resolve();

function write(command: string, args: Record<string, unknown>): Promise<void> {
  const result = pending.then(() => invoke<void>(command, args));
  pending = result.catch(() => {});
  return result;
}

export function subscriptionStatus(channelId: string) {
  return pending.then(() => invoke<boolean>('subscription_status', { channelId }));
}

export function subscribedChannels() {
  return pending.then(() => invoke<Channel[]>('subscription_channels'));
}

export function setSubscription(channelId: string, name: string, enabled: boolean, avatarUrl?: string | null) {
  return write('subscription_set', { channelId, name, enabled, avatarUrl: enabled ? avatarUrl ?? null : null });
}

export function subscriptionFilters() {
  return pending.then(() => invoke<Filters>('subscription_filters'));
}

export function saveFilters(settings: Filters) {
  return write('subscription_configure', { settings });
}
