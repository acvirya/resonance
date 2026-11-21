<script lang="ts" generics="T">
  import { onMount, tick, type Snippet } from 'svelte';
  import { virtualRange } from '$lib/services/virtual-range';

  let {
    items,
    rowHeight,
    children,
    getKey,
    label,
    maxHeight = '60vh',
    resetKey,
    scrollToIndex = -1,
    pageScroll = false,
    stickyHeader,
  }: {
    items: T[];
    rowHeight: number;
    children: Snippet<[T, number]>;
    getKey: (item: T, index: number) => string | number;
    label: string;
    maxHeight?: string;
    resetKey?: string | number;
    scrollToIndex?: number;
    pageScroll?: boolean;
    stickyHeader?: HTMLElement;
  } = $props();
  let viewport: HTMLDivElement | undefined;
  let scrollTop = $state(0);
  let height = $state(480);
  let frame = 0;
  let mounted = false;
  let scrollHost: HTMLElement | undefined;
  let previousResetKey: string | number | undefined;
  const range = $derived(virtualRange(items.length, scrollTop, height, rowHeight));
  const visible = $derived(items.slice(range.start, range.end));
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
    scrollHost = pageScroll ? (element.closest('main') ?? element) : element;
    mounted = true;
    measure();
    const observer = new ResizeObserver(() => {
      measure();
    });
    observer.observe(element);
    if (scrollHost !== element) {
      observer.observe(scrollHost);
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
    // Reset only for explicit navigation, never for refreshed track snapshots.
    const key = resetKey;
    if (key !== undefined && key !== previousResetKey && viewport) {
      previousResetKey = key;
      if (scrollHost) scrollHost.scrollTop = 0;
      scrollTop = 0;
    }
  });
  $effect(() => {
    const index = scrollToIndex;
    if (viewport && scrollHost && index >= 0) {
      scrollHost.scrollTop =
        offset() + Math.max(0, index * rowHeight - scrollHost.clientHeight / 2 + rowHeight / 2);
      measure();
    }
  });
  async function navigate(event: KeyboardEvent) {
    const element = viewport;
    if (!mounted || !element || !scrollHost) return;
    const row = (event.target as HTMLElement).closest<HTMLElement>('[data-virtual-index]');
    if (!row) return;
    const index = Number(row.dataset.virtualIndex);
    const inset = stickyHeader
      ? stickyHeader.getBoundingClientRect().height +
        (Number.parseFloat(getComputedStyle(stickyHeader).top) || 0)
      : 0;
    const page = Math.max(1, Math.floor((height - inset) / rowHeight));
    const target = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      Home: 0,
      End: items.length - 1,
      PageDown: index + page,
      PageUp: index - page,
    }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    const next = Math.min(items.length - 1, Math.max(0, target));
    const start = offset();
    if (start + next * rowHeight < scrollHost.scrollTop + inset)
      scrollHost.scrollTop = start + next * rowHeight - inset;
    else if (start + (next + 1) * rowHeight > scrollHost.scrollTop + height)
      scrollHost.scrollTop = start + (next + 1) * rowHeight - height;
    measure();
    await tick();
    if (!mounted || viewport !== element) return;
    const targetRow = element.querySelector<HTMLElement>(`[data-virtual-index="${next}"]`);
    targetRow
      ?.querySelector<HTMLElement>('[data-row-focus], [tabindex="0"], button')
      ?.focus({ preventScroll: true });
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={viewport}
  role="list"
  aria-label={label}
  onscroll={syncScroll}
  onkeydown={navigate}
  class={pageScroll ? 'min-h-0' : 'min-h-0 overflow-y-auto overscroll-contain'}
  style:height={pageScroll ? `${range.total}px` : `min(${range.total}px, ${maxHeight})`}
  style:overflow-anchor="none"
>
  <div class="relative" style:height={`${range.total}px`}>
    <div class="absolute inset-x-0 top-0" style:transform={`translateY(${range.offset}px)`}>
      {#each visible as item, offset (getKey(item, range.start + offset))}
        <div
          role="listitem"
          aria-setsize={items.length}
          aria-posinset={range.start + offset + 1}
          data-virtual-index={range.start + offset}
          style:height={`${rowHeight}px`}
        >
          {@render children(item, range.start + offset)}
        </div>
      {/each}
    </div>
  </div>
</div>
