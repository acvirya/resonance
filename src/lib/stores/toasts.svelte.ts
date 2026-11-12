import { untrack } from 'svelte';
export interface Toast {
  id: number;
  message: string;
  kind: 'error' | 'info';
}
export class ToastStore {
  items = $state.raw<Toast[]>([]);
  private nextId = 0;
  private timers = new Map<number, ReturnType<typeof setTimeout>>();
  show(message: unknown, kind: Toast['kind'] = 'error'): void {
    untrack(() => {
      const text = message instanceof Error ? message.message : String(message ?? '');
      if (!text.trim() || this.items.some((item) => item.message === text)) return;
      const id = ++this.nextId;
      if (this.items.length === 4) this.dismiss(this.items[0].id);
      this.items = [...this.items, { id, message: text, kind }];
      this.timers.set(
        id,
        setTimeout(() => this.dismiss(id), 8000),
      );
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
