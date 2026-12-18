<script lang="ts">
  import { onMount, tick, type Snippet } from 'svelte';
  import { fly, fade } from 'svelte/transition';
  import { X } from 'lucide-svelte';
  import { verticalSwipe } from '$lib/services/vertical-swipe';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { browser } from '$app/environment';
  import { getUiPlatform } from '$lib/platform';
  import { registerOverlayBack } from '$lib/services/overlay-back';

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
  const platform = getUiPlatform();
  const sheet = $derived(platform === 'mobile' || width < 768);
  onMount(() => {
    const releaseBack = registerOverlayBack(dismiss);
    const previous = document.activeElement;
    const preferred = surface.querySelector<HTMLElement>('[data-drawer-focus]');
    const initialFocus = platform === 'mobile'
      ? surface
      : preferred?.getClientRects().length ? preferred : (focusableControls()[0] ?? surface);
    initialFocus.focus({
      preventScroll: true,
    });
    return () => {
      releaseBack();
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
    if (event.shiftKey && (document.activeElement === first || document.activeElement === surface)) {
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
  class="drawer-layer fixed inset-x-0 top-[var(--chrome-top,44px)] bottom-0 z-40 flex {sheet
    ? 'items-end'
    : 'items-stretch justify-end'}"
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
    class="relative flex min-h-0 flex-col overflow-hidden border border-zinc-800 bg-zinc-950 shadow-2xl {sheet
      ? 'drawer-sheet w-full rounded-t-3xl'
      : 'h-full w-96 border-y-0 border-r-0'}"
    transition:fly={{ x: sheet ? 0 : 32, y: sheet ? 32 : 0, duration: reducedMotion ? 0 : 160 }}
  >
    {#if sheet}
      <div class="shrink-0" use:verticalSwipe={{ enabled: !busy, onDown: dismiss }}>
        <button
          class="flex h-7 w-full touch-pan-x items-center justify-center"
          aria-label={`Close ${label.toLowerCase()}`}
          disabled={busy}
          onclick={dismiss}><span class="h-1 w-10 rounded-full bg-zinc-600"></span></button
        >
      </div>
    {/if}
    {#if heading}
      <header class="flex shrink-0 items-start justify-between gap-2 px-5 pb-1 {sheet ? 'pt-2' : 'pt-4'}">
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
  .drawer-sheet {
    height: min(82dvh, calc(100% - 24px));
    padding: 0 env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left);
  }
</style>
