import { connectivity } from '$lib/stores/connectivity.svelte';

interface ResultPage<T, C, M> {
  items: T[];
  next: C | null;
  metadata?: M;
}

/** Sequential online search results keep their rows and their continuation on transient failures. */
export class AppendResults<T extends { id: string }, C, M = unknown> {
  results = $state.raw<T[]>([]);
  loading = $state(false);
  loadingMore = $state(false);
  error = $state('');
  moreError = $state('');
  resultVersion = $state(0);
  next = $state.raw<C | null>(null);
  metadata = $state.raw<M>();
  protected generation = 0;
  private ids = new Set<string>();
  private consumed = new Set<string>();
  private fetch?: (cursor: C | null) => Promise<ResultPage<T, C, M>>;

  start(fetch?: (cursor: C | null) => Promise<ResultPage<T, C, M>>): Promise<void> {
    this.generation++;
    this.resultVersion++;
    this.fetch = fetch;
    this.ids.clear();
    this.consumed.clear();
    this.results = [];
    this.next = null;
    this.metadata = undefined;
    this.loadingMore = this.loading = false;
    this.moreError = this.error = '';
    return this.load(null);
  }

  loadMore(): Promise<void> {
    if (this.loading || this.loadingMore || this.next === null) return Promise.resolve();
    return this.load(this.next);
  }

  protected appended(_items: T[]): void {}

  private async load(cursor: C | null): Promise<void> {
    if (!this.fetch) return;
    const generation = this.generation;
    const append = cursor !== null;
    if (append) {
      this.loadingMore = true;
      this.moreError = '';
    } else this.loading = true;
    try {
      const page = await this.fetch(cursor);
      if (generation !== this.generation) return;
      connectivity.succeeded();
      this.metadata = page.metadata;
      this.consumed.add(JSON.stringify(cursor));
      this.next = this.consumed.has(JSON.stringify(page.next)) ? null : page.next;
      const fresh = page.items.filter((item) => {
        if (this.ids.has(item.id)) return false;
        this.ids.add(item.id);
        return true;
      });
      if (!fresh.length) return;
      this.results = [...this.results, ...fresh];
      this.appended(fresh);
    } catch (error) {
      if (generation !== this.generation) return;
      connectivity.failed(error);
      if (append) this.moreError = String(error);
      else this.error = String(error);
    } finally {
      if (generation === this.generation) this.loadingMore = this.loading = false;
    }
  }
}
