<script lang="ts" generics="T">
  import { onMount, tick, untrack, type Snippet } from 'svelte';
  import { virtualRange } from '$lib/services/virtual-range';
  import { pendingPageScroll } from '$lib/services/page-scroll';

  let {
    items = [],
    source,
    rowHeight,
    children,
    getKey,
    label,
    maxHeight = '60vh',
    resetKey,
    scrollToIndex = -1,
    pageScroll = false,
    scrollContainer,
    stickyHeader,
    bottomInset = 0,
    onRenderRange,
    onNavigate,
  }: {
    items?: T[];
    source?: {
      total: number | null;
      get(index: number): T | undefined;
      request(start: number, end: number): void;
      read(start: number, end: number): Promise<T[] | undefined>;
    };
    rowHeight: number;
    children: Snippet<[T, number]>;
    getKey: (item: T, index: number) => string | number;
    label: string;
    maxHeight?: string;
    resetKey?: string | number;
    scrollToIndex?: number;
    pageScroll?: boolean;
    scrollContainer?: string;
    stickyHeader?: HTMLElement;
    bottomInset?: number;
    onRenderRange?: (rows: T[]) => void;
    onNavigate?: (from: number, to: number, extend: boolean) => void;
  } = $props();
  let viewport: HTMLDivElement | undefined;
  let scrollTop = $state(0);
  let height = $state(480);
  let frame = 0;
  let mounted = $state(false);
  let scrollHost: HTMLElement | undefined;
  let previousResetKey: string | number | undefined;
  const count = $derived(source ? (source.total ?? 0) : items.length);
  const externalScroll = $derived(pageScroll || Boolean(scrollContainer));
  const range = $derived(virtualRange(count, scrollTop, height, rowHeight));
  const visible = $derived(
    Array.from({ length: range.end - range.start }, (_, offset) => {
      const index = range.start + offset;
      return { index, item: source ? source.get(index) : items[index] };
    }),
  );
  let navigation = 0;
  let keyboardIndex = -1;
  function offset(): number {
    if (!viewport || !scrollHost || viewport === scrollHost) return 0;
    return (
      viewport.getBoundingClientRect().top -
      scrollHost.getBoundingClientRect().top +
      scrollHost.scrollTop
    );
  }
  function measure() {
    if (!mounted || !scrollHost) return;
    height = scrollHost.clientHeight;
    scrollTop = Math.max(0, scrollHost.scrollTop - offset());
  }
  function syncScroll() {
    const element = viewport;
    if (!mounted || !element || frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (mounted && viewport === element) measure();
    });
  }
  onMount(() => {
    const element = viewport!;
    const hostSelector = scrollContainer ?? (pageScroll ? 'main' : undefined);
    scrollHost = (hostSelector && element.closest<HTMLElement>(hostSelector)) || element;
    if (pageScroll && pendingPageScroll?.host === scrollHost) pendingPageScroll.apply();
    previousResetKey = resetKey;
    mounted = true;
    measure();
    const observer = new ResizeObserver(() => {
      measure();
    });
    // When controls above the list grow, its origin moves inside the page even
    // though neither the list height nor the scroller height has changed.
    for (let box: HTMLElement | null = element; box; box = box.parentElement) {
      observer.observe(box, { box: 'border-box' });
      if (box === scrollHost) break;
    }
    if (scrollHost !== element) {
      scrollHost.addEventListener('scroll', syncScroll, { passive: true });
    }
    return () => {
      mounted = false;
      scrollHost?.removeEventListener('scroll', syncScroll);
      observer.disconnect();
      cancelAnimationFrame(frame);
      frame = 0;
    };
  });
  $effect(() => {
    const { start, end } = range;
    if (mounted && source && start < end) untrack(() => source?.request(start, end));
  });
  $effect(() => {
    const { start, end } = range;
    if (mounted && onRenderRange && start < end) {
      const rows = items.slice(start, end);
      untrack(() => onRenderRange?.(rows));
    }
  });
  $effect(() => {
    // Reset only for explicit navigation, never for refreshed track snapshots.
    const key = resetKey;
    if (key !== undefined && key !== previousResetKey && viewport) {
      previousResetKey = key;
      keyboardIndex = -1;
      navigation++;
      if (scrollHost) scrollHost.scrollTop = 0;
      scrollTop = 0;
    }
  });
  $effect(() => {
    const index = scrollToIndex;
    if (viewport && scrollHost && index >= 0) {
      scrollHost.scrollTop = Math.max(
        0, offset() + index * rowHeight - scrollHost.clientHeight / 2 + rowHeight / 2,
      );
      measure();
    }
  });
  async function navigate(event: KeyboardEvent) {
    const element = viewport;
    if (!mounted || !element || !scrollHost || !count || event.defaultPrevented) return;
    const row = (event.target as HTMLElement).closest<HTMLElement>('[data-virtual-index]');
    if (!row && (event.target !== element || keyboardIndex < 0)) return;
    const index = row ? Number(row.dataset.virtualIndex) : keyboardIndex;
    const inset = stickyHeader
      ? stickyHeader.getBoundingClientRect().height +
        (Number.parseFloat(getComputedStyle(stickyHeader).top) || 0)
      : pageScroll
        ? Number.parseFloat(getComputedStyle(element).getPropertyValue('--page-header-height')) || 0
        : 0;
    const page = Math.max(1, Math.floor((height - inset - bottomInset) / rowHeight));
    const target = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      Home: 0,
      End: count - 1,
      PageDown: index + page,
      PageUp: index - page,
    }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    const next = Math.min(count - 1, Math.max(0, target));
    const request = ++navigation;
    // The focused row can unmount as soon as we scroll. Keep subsequent keys
    // on the list while its destination loads, and respect focus moving away.
    keyboardIndex = next;
    element.focus({ preventScroll: true });
    onNavigate?.(index, next, event.shiftKey);
    const start = offset();
    if (start + next * rowHeight < scrollHost.scrollTop + inset)
      scrollHost.scrollTop = start + next * rowHeight - inset;
    else if (start + (next + 1) * rowHeight > scrollHost.scrollTop + height - bottomInset)
      scrollHost.scrollTop = start + (next + 1) * rowHeight - height + bottomInset;
    measure();
    if (source && source.get(next) === undefined) await source.read(next, next + 1);
    await tick();
    if (!mounted || document.activeElement !== element || navigation !== request) return;
    const targetRow = element.querySelector<HTMLElement>(`[data-virtual-index="${next}"]`);
    if (!targetRow) return;
    const control = targetRow.querySelector<HTMLElement>(
      ':is([data-row-focus], [tabindex="0"], button):not(:disabled)',
    );
    if (!control) targetRow.tabIndex = -1;
    (control ?? targetRow).focus({ preventScroll: true });
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={viewport}
  role="list"
  tabindex="-1"
  aria-label={label}
  onscroll={syncScroll}
  onkeydown={navigate}
  class={externalScroll ? 'min-h-0' : 'min-h-0 overflow-y-auto overscroll-contain'}
  style:height={externalScroll ? `${range.total}px` : `min(${range.total}px, ${maxHeight})`}
  style:overflow-anchor="none"
>
  <div class="relative" style:height={`${range.total}px`}>
    <div class="absolute inset-x-0 top-0" style:transform={`translateY(${range.offset}px)`}>
      {#each visible as { item, index } (item === undefined ? `placeholder:${index}` : getKey(item, index))}
        <div
          role={item === undefined ? 'presentation' : 'listitem'}
          aria-setsize={item === undefined ? undefined : count}
          aria-posinset={item === undefined ? undefined : index + 1}
          data-virtual-index={item === undefined ? undefined : index}
          style:height={`${rowHeight}px`}
        >
          {#if item !== undefined}
            {@render children(item, index)}
          {:else}
            <div
              aria-hidden="true"
              class="mx-2 flex h-full items-center gap-3 border-b border-zinc-900/50"
            >
              <span class="size-9 shrink-0 rounded-lg bg-zinc-900"></span>
              <span class="h-2 w-1/4 rounded bg-zinc-900"></span>
            </div>
          {/if}
        </div>
      {/each}
    </div>
  </div>
</div>
