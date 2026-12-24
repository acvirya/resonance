export interface RangePage<T, M> {
  items: T[];
  total: number;
  metadata?: M;
}

/** A viewport-driven, bounded cache. Offsets are independent of previously visited pages. */
export class RangeLoader<T, M = unknown> {
  total = $state<number | null>(null);
  metadata = $state.raw<M>();
  error = $state('');
  pending = $state(false);
  private pages = $state.raw(new Map<number, T[]>());
  private refreshing = $state.raw<Map<number, T[]>>();
  private flights = new Map<number, Promise<T[] | undefined>>();
  private fetch?: (offset: number) => Promise<RangePage<T, M>>;
  private generation = 0;
  private active = new Set<Promise<T[] | undefined>>();
  private viewport = { start: 0, end: 1 };
  private prefetch?: ReturnType<typeof setTimeout>;
  private failedOffset?: number;

  constructor(
    private readonly size: number,
    private readonly maxPages = 8,
    private readonly accept?: (page: RangePage<T, M>) => void,
  ) {}

  private offset(index: number) {
    return Math.floor(Math.max(0, index) / this.size) * this.size;
  }

  get(index: number): T | undefined {
    const offset = this.offset(index);
    return (this.refreshing ?? this.pages).get(offset)?.[index - offset];
  }

  get revision(): number {
    return this.generation;
  }

  reset(fetch: (offset: number) => Promise<RangePage<T, M>>, initial?: number): void {
    this.stop();
    this.fetch = fetch;
    if (initial !== undefined) {
      this.viewport = { start: initial, end: initial + 1 };
      this.total = null;
      this.metadata = undefined;
    }
    if (this.total === 0) this.total = null;
    // Keep mounted rows stable while refreshing the same query. Reads and requests
    // still go through the fresh cache, including after another refresh interrupts this one.
    const refreshing = new Map<number, T[]>();
    if (initial === undefined) {
      for (const [offset, items] of this.refreshing ?? this.pages) {
        if (this.isVisible(offset)) refreshing.set(offset, items);
      }
    }
    this.refreshing = refreshing.size ? refreshing : undefined;
    this.pages = new Map();
    this.retry();
  }

  stop(): void {
    this.generation++;
    this.fetch = undefined;
    this.flights.clear();
    clearTimeout(this.prefetch);
    this.pending = false;
  }

  request(start: number, end: number): void {
    if (end <= start) return;
    this.viewport = { start, end };
    this.publishRefresh();
    if (this.pages.size > this.maxPages) this.pages = this.trim(new Map(this.pages));
    if (this.failedOffset !== undefined && !this.isVisible(this.failedOffset)) {
      this.failedOffset = undefined;
      this.error = '';
    }
    this.pump();
  }

  retry(): void {
    this.failedOffset = undefined;
    this.error = '';
    this.pump();
  }

  private isVisible(offset: number): boolean {
    const { start, end } = this.viewport;
    const lastIndex = (this.total ?? end) - 1;
    return offset < Math.min(end, lastIndex + 1) && offset + this.size > Math.min(start, lastIndex);
  }

  private trim(pages: Map<number, T[]>): Map<number, T[]> {
    if (pages.size <= this.maxPages) return pages;
    const center = this.offset(this.viewport.start);
    const offscreen = [...pages.keys()]
      .filter((offset) => !this.isVisible(offset))
      .sort((a, b) => Math.abs(b - center) - Math.abs(a - center));
    for (const offset of offscreen.slice(0, pages.size - this.maxPages)) pages.delete(offset);
    return pages;
  }

  private publishRefresh(): void {
    // Insertions and deletions shift IDs across page boundaries. Replace the
    // visible snapshot together, or release it when scrolling outside it.
    if (this.refreshing && (!this.viewportNeedsPage() || this.viewportNeedsPage(this.refreshing)))
      this.refreshing = undefined;
  }

  private pump(): void {
    clearTimeout(this.prefetch);
    if (!this.fetch || this.error || this.total === 0) return;
    const { start, end } = this.viewport;
    const last = this.total === null ? end - 1 : Math.min(end - 1, this.total - 1);
    const first = this.offset(Math.min(start, last));
    for (let offset = first; offset <= last && this.active.size < 2; offset += this.size) {
      if (!this.pages.has(offset)) void this.load(offset, true);
    }
    this.pending = this.viewportNeedsPage() || this.total === null;
    if (this.total === null || this.active.size || this.pending) return;
    const next = this.offset(last) + this.size;
    const previous = first - this.size;
    const edge = Math.ceil(this.size / 4);
    const neighbor =
      next - last <= edge && next < this.total && !this.pages.has(next)
        ? next
        : start - first < edge && previous >= 0 && !this.pages.has(previous)
          ? previous
          : undefined;
    if (neighbor !== undefined) {
      this.prefetch = setTimeout(() => {
        if (!this.active.size) void this.load(neighbor, false);
      }, 180);
    }
  }

  private load(offset: number, report: boolean): Promise<T[] | undefined> {
    const cached = this.pages.get(offset);
    if (cached) return Promise.resolve(cached);
    const existing = this.flights.get(offset);
    if (existing) return existing;
    const fetch = this.fetch;
    if (!fetch) return Promise.resolve(undefined);
    const generation = this.generation;
    const task = Promise.resolve()
      .then(() => fetch(offset))
      .then(({ items, total, metadata }) => {
        if (this.generation !== generation) return undefined;
        this.total = total;
        this.metadata = metadata;
        this.accept?.({ items, total, metadata });
        this.pages = this.trim(new Map(this.pages).set(offset, items));
        this.publishRefresh();
        return items;
      })
      .catch((error: unknown) => {
        if (this.generation !== generation) return undefined;
        // A speculative request can become visible before it finishes.
        if (this.total === null || this.isVisible(offset)) {
          this.failedOffset = offset;
          this.error = String(error);
        }
        return undefined;
      })
      .finally(() => {
        this.active.delete(task);
        if (this.generation === generation) this.flights.delete(offset);
        this.pending = false;
        if (report || this.generation !== generation || this.viewportNeedsPage()) this.pump();
      });
    this.flights.set(offset, task);
    this.active.add(task);
    return task;
  }

  private viewportNeedsPage(pages = this.pages): boolean {
    const { start, end } = this.viewport;
    if (this.total === null || this.total === 0) return false;
    for (
      let index = this.offset(Math.min(start, this.total - 1));
      index < Math.min(end, this.total);
      index += this.size
    ) {
      if (!pages.has(index)) return true;
    }
    return false;
  }

  async read(start: number, end: number, signal?: AbortSignal): Promise<T[] | undefined> {
    const generation = this.generation;
    const interrupted = () => signal?.aborted || generation !== this.generation;
    if (interrupted()) return;
    const rows: T[] = [];
    for (
      let offset = this.offset(start);
      offset < Math.min(end, this.total ?? end);
      offset += this.size
    ) {
      while (!this.pages.has(offset) && !this.flights.has(offset) && this.active.size >= 2) {
        await Promise.race(this.active);
        if (interrupted()) return;
      }
      const page = await this.load(offset, true);
      if (!page || interrupted()) return;
      rows.push(...page.slice(Math.max(0, start - offset), end - offset));
    }
    return rows;
  }
}
