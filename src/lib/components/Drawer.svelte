<script lang="ts">
  import { onMount, tick, type Snippet } from 'svelte';
  import { fly, fade } from 'svelte/transition';
  import { X } from 'lucide-svelte';
  import { verticalSwipe } from '$lib/services/vertical-swipe';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { browser } from '$app/environment';

  let {
    label,
    heading,
    onclose,
    children,
    fallbackFocus,
    busy = false,
  }: {
    label: string;
    heading?: string;
    onclose: () => void;
    children: Snippet;
    fallbackFocus?: string;
    busy?: boolean;
  } = $props();
  let width = $state(1280);
  let surface: HTMLElement;
  const reducedMotion = browser && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const mobile = $derived(width < 768);
  onMount(() => {
    const previous = document.activeElement;
    const preferred = surface.querySelector<HTMLElement>('[data-drawer-focus]');
    (preferred?.getClientRects().length ? preferred : (focusableControls()[0] ?? surface)).focus({
      preventScroll: true,
    });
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
  function dismiss() {
    if (!busy) onclose();
  }

  function focusableControls() {
    return [
      ...surface.querySelectorAll<HTMLElement>(
        'button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), a[href], [tabindex="0"]',
      ),
    ].filter((element) => element.getClientRects().length);
  }

  function keydown(event: KeyboardEvent) {
    if (contextMenu.isOpen) return;
    if (event.key === 'Escape') {
      event.stopPropagation();
      dismiss();
    }
    if (event.key !== 'Tab') return;
    const controls = focusableControls();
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
    disabled={busy}
    onclick={dismiss}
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
    <div
      class="shrink-0 md:hidden"
      use:verticalSwipe={{ enabled: mobile && !busy, onDown: dismiss }}
    >
      <button
        class="flex h-7 w-full touch-pan-x items-center justify-center"
        aria-label={`Close ${label.toLowerCase()}`}
        disabled={busy}
        onclick={dismiss}><span class="h-1 w-10 rounded-full bg-zinc-600"></span></button
      >
    </div>
    {#if heading}
      <header class="flex shrink-0 items-start justify-between gap-2 px-5 pt-2 pb-1 md:pt-4">
        <h2 class="min-w-0 py-2 text-xl font-semibold wrap-anywhere">{heading}</h2>
        <button
          type="button"
          class="icon-button shrink-0"
          aria-label="Close dialog"
          disabled={busy}
          onclick={dismiss}><X class="size-5" aria-hidden="true" /></button
        >
      </header>
    {/if}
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
