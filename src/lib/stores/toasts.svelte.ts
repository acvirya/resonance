import { untrack } from 'svelte';
import { recordError } from '$lib/services/error-log';
import { redactErrorText } from '$lib/services/error-text';
export interface Toast {
  id: number;
  message: string;
  kind: 'error' | 'info';
  actions?: { label: string; run: () => void | Promise<unknown> }[];
}
export class ToastStore {
  items = $state.raw<Toast[]>([]);
  private nextId = 0;
  private timers = new Map<number, ReturnType<typeof setTimeout>>();
  show(message: unknown, kind: Toast['kind'] = 'error', actions?: Toast['actions'], log = true): number | undefined {
    return untrack(() => {
      const detail = message instanceof Error ? message.message : String(message ?? '');
      const text = kind === 'error' ? redactErrorText(detail) : detail;
      if (!text.trim() || this.items.some((item) => item.message === text)) return;
      if (kind === 'error' && log) recordError('Application', message, globalThis.location?.pathname);
      const id = ++this.nextId;
      if (this.items.length === 4) this.dismiss(this.items[0].id);
      this.items = [...this.items, { id, message: text, kind, actions }];
      this.timers.set(
        id,
        setTimeout(() => this.dismiss(id), actions?.length ? 20_000 : 8000),
      );
      return id;
    });
  }
  dismiss(id: number): void {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
    this.items = this.items.filter((item) => item.id !== id);
  }
  clear(): void {
    for (const item of this.items) this.dismiss(item.id);
  }
}
export const toasts = new ToastStore();
