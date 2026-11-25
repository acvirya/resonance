import { pageMemory } from '$lib/stores/page-memory.svelte';

export let pendingPageScroll:
  { host: HTMLElement; apply: () => void; cancel: () => void } | undefined;

export function resetPageScroll(url: URL): void {
  pendingPageScroll?.cancel();
  const view = pageMemory.get(url.pathname + url.search);
  view.scroll = 0;
  pageMemory.save(view);
  document.querySelector('main')?.scrollTo({ top: 0 });
}

export function restorePageScroll(
  main: HTMLElement,
  target: number,
  onInterrupt: () => void,
): void {
  pendingPageScroll?.cancel();
  if (target === 0) {
    main.scrollTop = 0;
    return;
  }
  const input = new AbortController();
  const finish = () => {
    observer.disconnect();
    clearTimeout(timeout);
    input.abort();
    pendingPageScroll = undefined;
  };
  const restore = () => {
    if (input.signal.aborted) return;
    main.scrollTop = target;
    if (main.scrollHeight - main.clientHeight >= target) finish();
  };
  const observer = new ResizeObserver(restore);
  observer.observe(main);
  if (main.firstElementChild) observer.observe(main.firstElementChild);
  const timeout = setTimeout(() => {
    main.scrollTop = target;
    finish();
  }, 10_000);
  const interrupt = () => {
    finish();
    onInterrupt();
  };
  main.addEventListener('wheel', interrupt, { passive: true, signal: input.signal });
  main.addEventListener('touchstart', interrupt, { passive: true, signal: input.signal });
  main.addEventListener('pointerdown', interrupt, { signal: input.signal });
  main.addEventListener('keydown', interrupt, { signal: input.signal });
  pendingPageScroll = { host: main, apply: restore, cancel: finish };
  restore();
}
