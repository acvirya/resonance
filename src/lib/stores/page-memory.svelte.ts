/** Bounded navigation state, separate from catalogue/audio and manual Undo. */
export class PageView {
  search = $state('');
  offlineOnly = $state(false);
  offset = $state(0);
  sortKey = $state('');
  scroll = 0;
  snapshot() {
    return {
      search: this.search,
      offlineOnly: this.offlineOnly,
      offset: this.offset,
      sortKey: this.sortKey,
      scroll: this.scroll,
    };
  }
}
export class PageMemory {
  private entries = new Map<string, PageView>();
  private restored = false;
  private timer?: ReturnType<typeof setTimeout>;
  get(key: string): PageView {
    if (!this.restored && typeof sessionStorage !== 'undefined') {
      this.restored = true;
      try {
        const saved: unknown = JSON.parse(
          sessionStorage.getItem('resonance.navigation.v1') ?? '[]',
        );
        if (Array.isArray(saved))
          for (const [key, value] of saved.slice(-100)) {
            if (typeof key !== 'string' || key.length > 1000 || !value || typeof value !== 'object')
              continue;
            const view = new PageView();
            view.search = typeof value.search === 'string' ? value.search.slice(0, 500) : '';
            view.offlineOnly = value.offlineOnly === true;
            view.offset =
              Number.isSafeInteger(value.offset) && value.offset >= 0 ? value.offset : 0;
            view.sortKey = typeof value.sortKey === 'string' ? value.sortKey.slice(0, 100) : '';
            view.scroll = Number.isFinite(value.scroll) && value.scroll >= 0 ? value.scroll : 0;
            this.entries.set(key, view);
          }
      } catch {
        /* A corrupt or unavailable session store must not block navigation. */
      }
    }
    let view = this.entries.get(key);
    if (!view) {
      view = new PageView();
      this.entries.set(key, view);
    } else {
      this.entries.delete(key);
      this.entries.set(key, view);
    }
    while (this.entries.size > 100) this.entries.delete(this.entries.keys().next().value!);
    return view;
  }
  save(view: PageView): void {
    view.snapshot(); // Track only view fields when called from a component effect.
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.flush(), 100);
  }
  flush(): void {
    clearTimeout(this.timer);
    try {
      sessionStorage.setItem(
        'resonance.navigation.v1',
        JSON.stringify([...this.entries].map(([key, value]) => [key, value.snapshot()])),
      );
    } catch {
      /* In-memory restoration still works when browser storage is full. */
    }
  }
}
export const pageMemory = new PageMemory();
