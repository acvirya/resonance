import { SvelteSet } from 'svelte/reactivity';
/** Selection belongs to the current result set. Virtual lists can select all without loading every row. */
export class TrackSelection {
  ids = new SvelteSet<string>();
  active = $state(false);
  allResults = $state(false);
  private excluded = new SvelteSet<string>();
  private anchor: string | null = null;
  has(id: string): boolean {
    return this.allResults ? !this.excluded.has(id) : this.ids.has(id);
  }
  count(total: number): number {
    return this.allResults ? Math.max(0, total - this.excluded.size) : this.ids.size;
  }
  private add(id: string): void {
    if (this.allResults) this.excluded.delete(id);
    else this.ids.add(id);
  }
  private resetMembership(): void {
    this.allResults = false;
    this.ids.clear();
    this.excluded.clear();
  }
  clear(): void {
    this.resetMembership();
    this.active = false;
    this.anchor = null;
  }
  selectOnly(id: string): void {
    this.resetMembership();
    this.ids.add(id);
    this.active = true;
    this.anchor = id;
  }
  include(id: string, order: string[]): void {
    if (!order.includes(id)) return;
    this.active = true;
    this.add(id);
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
      if (!additive) this.resetMembership();
      for (const key of order.slice(Math.min(from, to), Math.max(from, to) + 1)) this.add(key);
    } else {
      if (this.allResults && this.has(id)) this.excluded.add(id);
      else if (this.has(id)) this.ids.delete(id);
      else this.add(id);
      this.anchor = id;
    }
  }
  all(ids: string[], replace = false): void {
    if (replace) this.resetMembership();
    this.active = true;
    ids.forEach((id) => this.add(id));
  }
  selectAllResults(): void {
    this.ids.clear();
    this.excluded.clear();
    this.active = true;
    this.allResults = true;
  }
  retain(ids: string[]): void {
    const keep = new Set(ids);
    for (const id of this.ids) if (!keep.has(id)) this.ids.delete(id);
    if (this.anchor && !keep.has(this.anchor)) this.anchor = null;
  }
}
