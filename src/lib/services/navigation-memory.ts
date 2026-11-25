import { afterNavigate, beforeNavigate } from '$app/navigation';
import { onMount } from 'svelte';
import { pageMemory } from '$lib/stores/page-memory.svelte';

/** Restore the actual main scroller after asynchronous/virtual content arrives. */
export function connectNavigationMemory(): void {
  let key = '';
  let stop = () => {};
  let restoring = false;
  const routeKey = (url: URL) => url.pathname + url.search;
  const capture = () => {
    if (!key || restoring) return;
    const main = document.querySelector('main');
    if (main) {
      const view = pageMemory.get(key);
      view.scroll = main.scrollTop;
      pageMemory.save(view);
    }
  };
  beforeNavigate(() => {
    capture();
    stop();
  });
  afterNavigate(({ to }) => {
    stop();
    if (!to) return;
    key = routeKey(to.url);
    const main = document.querySelector('main');
    if (!main) return;
    const target = pageMemory.get(key).scroll;
    if (target === 0) {
      main.scrollTop = 0;
      return;
    }
    restoring = true;
    let frame = 0;
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      restoring = false;
      observer.disconnect();
      clearTimeout(timeout);
      cancelAnimationFrame(frame);
      main.removeEventListener('wheel', finish);
      main.removeEventListener('touchstart', finish);
      main.removeEventListener('keydown', finish);
    };
    const restore = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        main.scrollTop = target;
        // A second frame lets VirtualList apply its initial reset before we finish.
        if (main.scrollHeight - main.clientHeight >= target)
          frame = requestAnimationFrame(() => {
            main.scrollTop = target;
            finish();
          });
      });
    };
    const observer = new ResizeObserver(restore);
    observer.observe(main);
    if (main.firstElementChild) observer.observe(main.firstElementChild);
    const timeout = setTimeout(() => {
      main.scrollTop = target;
      finish();
    }, 10_000);
    main.addEventListener('wheel', finish, { passive: true });
    main.addEventListener('touchstart', finish, { passive: true });
    main.addEventListener('keydown', finish);
    stop = finish;
    restore();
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
      stop();
      document.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('pagehide', persist);
    };
  });
}
