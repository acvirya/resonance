import { invoke, isTauri } from '@tauri-apps/api/core';
import { releaseListener } from '$lib/services/subscribe-with-retry';
import { recordError } from '$lib/services/error-log';
import { listen } from '@tauri-apps/api/event';
import { toasts } from './toasts.svelte';

type Offer = { id: string; version: string; notes: string; rollback: boolean };
type Status = { configured: boolean; currentVersion: string; offer: Offer | null };
type Progress = { received: number; total?: number; phase: string };

class AppUpdates {
  status = $state<Status | null>(null);
  retry = $state<(() => void) | null>(null);
  android = $state(false);
  busy = $state(false);
  confirm = $state(false);
  progress = $state<Progress | null>(null);
  message = $state('');
  private notifiedVersion = '';

  private notify = () => {
    const offer = this.status?.offer;
    if (
      document.hidden ||
      !this.status?.configured ||
      !offer ||
      offer.rollback ||
      this.confirm ||
      offer.version === this.notifiedVersion
    )
      return;
    this.notifiedVersion = offer.version;
    toasts.show(`Resonance ${offer.version} is available.`, 'info', [
      {
        label: 'Review update',
        run: () => {
          if (this.status?.offer?.id === offer.id && !this.busy) this.confirm = true;
        },
      },
    ]);
  };

  connect(platform: string) {
    if (!isTauri() || platform === 'web') return;
    this.status = null;
    this.android = false;
    let disposed = false;
    let earlyOffer: Offer | undefined;
    let watchingOffers = false;
    const cleanup: (() => void)[] = [];
    const release = (stop: () => void) =>
      void releaseListener(stop, (error) => recordError('Updates', error, 'Stop listener'));
    const register = (stop: () => void) => {
      if (disposed) release(stop);
      else cleanup.push(stop);
    };
    const watchOffers = async () => {
      register(
        await listen<Offer>('update-available', ({ payload }) => {
          if (disposed) return;
          if (!this.status) {
            earlyOffer = payload;
            return;
          }
          this.status.offer = payload;
          this.message = '';
          this.notify();
        }),
      );
      watchingOffers = true;
    };
    const start = async () => {
      if (platform === 'mobile' && !this.android) {
        if ((await invoke('app_platform')) !== 'android' || disposed) return;
        this.android = true;
      }
      if (!watchingOffers) await watchOffers();
      if (disposed) return;
      const status = await invoke<Status>('update_status');
      if (disposed) return;
      if (!this.android && status.configured) {
        register(
          await listen<Progress>('update-progress', ({ payload }) => {
            if (!disposed) this.progress = payload;
          }),
        );
        if (disposed) return;
      }
      this.status = { ...status, offer: earlyOffer ?? status.offer };
      document.addEventListener('visibilitychange', this.notify);
      cleanup.push(() => document.removeEventListener('visibilitychange', this.notify));
      this.notify();
    };
    const attempt = () => {
      this.retry = null;
      void start().catch((error) => {
        if (disposed) return;
        this.retry = attempt;
        toasts.show(error);
      });
    };
    attempt();
    return () => {
      disposed = true;
      this.retry = null;
      cleanup.forEach(release);
    };
  }

  async check(rollback: boolean) {
    if (!this.status?.configured || this.busy) return;
    this.busy = true;
    this.message = '';
    try {
      const offer = await invoke<Offer | null>('update_check', { rollback });
      this.status.offer = offer;
      this.message = offer
        ? ''
        : rollback
          ? 'No previous version is available.'
          : 'You are running the latest version.';
      this.confirm = !!offer;
      if (offer && !offer.rollback) this.notifiedVersion = offer.version;
    } catch (e) {
      toasts.show(e);
    } finally {
      this.busy = false;
    }
  }

  async install() {
    if (!this.status?.offer || this.busy) return;
    this.busy = true;
    this.progress = null;
    try {
      await invoke(this.android ? 'open_android_release' : 'update_install', {
        offerId: this.status.offer.id,
      });
      this.confirm = false;
    } catch (e) {
      toasts.show(e);
    } finally {
      this.busy = false;
      this.progress = null;
    }
  }
}

export const updates = new AppUpdates();
