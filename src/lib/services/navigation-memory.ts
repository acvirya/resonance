import { afterNavigate, beforeNavigate } from '$app/navigation';
import { onMount } from 'svelte';
import { pageMemory } from '$lib/stores/page-memory.svelte';
import { pendingPageScroll, restorePageScroll } from './page-scroll';

const routeKey = (url: URL) => url.pathname + url.search;

/** Restore the actual main scroller after asynchronous/virtual content arrives. */
export function connectNavigationMemory(): void {
  let key = '';
  const capture = () => {
    if (!key || pendingPageScroll) return;
    const main = document.querySelector('main');
    if (main) {
      const view = pageMemory.get(key);
      view.scroll = main.scrollTop;
      pageMemory.save(view);
    }
  };
  beforeNavigate(({ willUnload }) => {
    capture();
    // pagehide still needs the pending destination when a reload interrupts loading.
    if (!willUnload) pendingPageScroll?.cancel();
  });
  afterNavigate(({ to }) => {
    pendingPageScroll?.cancel();
    if (!to) return;
    key = routeKey(to.url);
    const main = document.querySelector('main');
    if (!main) return;
    const target = pageMemory.get(key).scroll;
    restorePageScroll(main, target, capture);
  });
  onMount(() => {
    const onScroll = (event: Event) => {
      if (event.target === document.querySelector('main')) capture();
    };
    document.addEventListener('scroll', onScroll, true);
    const persist = () => {
      capture();
      pageMemory.flush();
    };
    window.addEventListener('pagehide', persist);
    return () => {
      persist();
      pendingPageScroll?.cancel();
      document.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('pagehide', persist);
    };
  });
}
