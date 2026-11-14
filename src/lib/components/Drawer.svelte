<script lang="ts">
  import { onMount, tick, type Snippet } from 'svelte';
  import { fly, fade } from 'svelte/transition';
  import { verticalSwipe } from '$lib/services/vertical-swipe';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { browser } from '$app/environment';

  let {
    label,
    onclose,
    children,
    fallbackFocus,
  }: {
    label: string;
    onclose: () => void;
    children: Snippet;
    fallbackFocus?: string;
  } = $props();
  let width = $state(1280);
  let surface: HTMLElement;
  const reducedMotion = browser && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const mobile = $derived(width < 768);
  onMount(() => {
    const previous = document.activeElement;
    (
      surface.querySelector<HTMLElement>('[data-drawer-focus]') ??
      surface.querySelector<HTMLElement>('input, button')
    )?.focus({ preventScroll: true });
    return () => {
      contextMenu.closeWithin(surface);
      void tick().then(() => {
        if (
          previous instanceof HTMLElement &&
          previous !== document.body &&
          previous.isConnected &&
          !previous.closest('[inert]') &&
          previous.getClientRects().length
        )
          previous.focus({ preventScroll: true });
        else if (fallbackFocus)
          document.querySelector<HTMLElement>(fallbackFocus)?.focus({ preventScroll: true });
      });
    };
  });
  function keydown(event: KeyboardEvent) {
    if (contextMenu.isOpen) return;
    if (event.key === 'Escape') {
      event.stopPropagation();
      onclose();
    }
    if (event.key !== 'Tab') return;
    const controls = [
      ...surface.querySelectorAll<HTMLElement>(
        'button:not(:disabled), input:not(:disabled), a[href], [tabindex="0"]',
      ),
    ].filter((element) => element.getClientRects().length);
    const first = controls[0],
      last = controls.at(-1);
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  }
</script>

<svelte:window bind:innerWidth={width} />
<div
  class="drawer-layer fixed inset-x-0 top-11 bottom-0 z-40 flex items-end md:items-stretch md:justify-end"
>
  <button
    aria-label={`Dismiss ${label.toLowerCase()}`}
    tabindex="-1"
    class="absolute inset-0 bg-black/55 backdrop-blur-sm"
    onclick={onclose}
    transition:fade={{ duration: reducedMotion ? 0 : 140 }}
  ></button>
  <div
    bind:this={surface}
    role="dialog"
    aria-modal="true"
    aria-label={label}
    tabindex="-1"
    onkeydown={keydown}
    class="drawer-surface relative flex min-h-0 w-full flex-col overflow-hidden rounded-t-3xl border border-zinc-800 bg-zinc-950 shadow-2xl md:w-96 md:rounded-none md:border-y-0 md:border-r-0"
    transition:fly={{ x: mobile ? 0 : 32, y: mobile ? 32 : 0, duration: reducedMotion ? 0 : 160 }}
  >
    <div class="shrink-0 md:hidden" use:verticalSwipe={{ enabled: mobile, onDown: onclose }}>
      <button
        class="flex h-7 w-full touch-pan-x items-center justify-center"
        aria-label={`Close ${label.toLowerCase()}`}
        onclick={onclose}><span class="h-1 w-10 rounded-full bg-zinc-600"></span></button
      >
    </div>
    {@render children()}
  </div>
</div>

<style>
  .drawer-surface {
    height: min(82dvh, calc(100% - 24px));
  }
  @media (min-width: 768px) {
    .drawer-surface {
      height: 100%;
    }
  }
</style>
