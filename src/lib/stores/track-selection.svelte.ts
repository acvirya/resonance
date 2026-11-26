import { SvelteSet } from 'svelte/reactivity';
/** Selection belongs to the current result page. Track identity survives metadata refreshes. */
export class TrackSelection {
  ids = new SvelteSet<string>();
  active = $state(false);
  private anchor: string | null = null;
  clear(): void {
    this.ids.clear();
    this.active = false;
    this.anchor = null;
  }
  selectOnly(id: string): void {
    this.ids.clear();
    this.ids.add(id);
    this.active = true;
    this.anchor = id;
  }
  include(id: string, order: string[]): void {
    if (!order.includes(id)) return;
    this.active = true;
    this.ids.add(id);
    this.anchor = id;
  }
  includeRange(order: string[], from: number, to: number): void {
    if (!order[from] || !order[to]) return;
    this.all(order.slice(Math.min(from, to), Math.max(from, to) + 1));
    this.anchor = order[to];
  }
  select(id: string, order: string[], range = false, additive = false): void {
    this.active = true;
    const from = this.anchor === null ? -1 : order.indexOf(this.anchor);
    const to = order.indexOf(id);
    if (to < 0) return;
    if (range && from >= 0) {
      if (!additive) this.ids.clear();
      for (const key of order.slice(Math.min(from, to), Math.max(from, to) + 1)) this.ids.add(key);
    } else {
      if (this.ids.has(id)) this.ids.delete(id);
      else this.ids.add(id);
      this.anchor = id;
    }
  }
  all(ids: string[]): void {
    this.active = true;
    ids.forEach((id) => this.ids.add(id));
  }
  retain(ids: string[]): void {
    const keep = new Set(ids);
    for (const id of this.ids) if (!keep.has(id)) this.ids.delete(id);
    if (this.anchor && !keep.has(this.anchor)) this.anchor = null;
  }
}
