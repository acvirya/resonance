<script lang="ts">
  import { X } from 'lucide-svelte';
  import { onMount, type Snippet } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import { backdropMotion, overlayMotion } from './overlay-motion';
  import { registerOverlayBack } from '$lib/services/overlay-back';

  let {
    title,
    onclose,
    children,
    busy = false,
    width = 'md',
    descriptionId,
    actions,
  }: {
    title: string;
    onclose: () => void;
    children: Snippet;
    busy?: boolean;
    width?: 'md' | '2xl';
    descriptionId?: string;
    actions?: Snippet;
  } = $props();
  const titleId = $props.id();
  let dialog: HTMLDivElement;

  onMount(() => {
    const releaseBack = registerOverlayBack(dismiss);
    const previous = document.activeElement;
    (dialog.querySelector<HTMLElement>('[data-initial-focus]:not(input, textarea, select)') ?? dialog).focus({ preventScroll: true });
    return () => {
      releaseBack();
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus({ preventScroll: true });
    };
  });

  function dismiss() {
    if (!busy) onclose();
  }

  function keydown(event: KeyboardEvent) {
    event.stopPropagation();
    if (event.key === 'Escape') {
      event.preventDefault();
      dismiss();
    }
    if (event.key !== 'Tab') return;
    const controls = [
      ...dialog.querySelectorAll<HTMLElement>(
        'input:not(:disabled), textarea:not(:disabled), select:not(:disabled), button:not(:disabled), a[href]',
      ),
    ].filter((control) => control.tabIndex >= 0);
    const first = controls[0];
    const last = controls.at(-1);
    const active = document.activeElement;
    if (
      !controls.length ||
      active === dialog ||
      (event.shiftKey ? active === first : active === last)
    ) {
      event.preventDefault();
      (event.shiftKey ? last : first)?.focus();
    }
  }
</script>

<div class="fixed inset-x-0 top-[var(--chrome-top,44px)] bottom-0 z-50 flex items-center justify-center p-3 sm:p-6">
  <button
    type="button"
    class="absolute inset-0 bg-black/70 backdrop-blur-sm"
    aria-label="Cancel dialog"
    tabindex="-1"
    disabled={busy}
    onclick={dismiss}
    transition:fade|global={backdropMotion()}
  ></button>
  <div
    bind:this={dialog}
    role={descriptionId ? 'alertdialog' : 'dialog'}
    aria-modal="true"
    aria-labelledby={titleId}
    aria-describedby={descriptionId}
    tabindex="-1"
    onkeydown={keydown}
    transition:fly|global={overlayMotion('modal')}
    class="relative flex max-h-full w-full min-w-0 flex-col rounded-2xl border border-zinc-700 bg-zinc-900 {width ===
    'md'
      ? 'max-w-md'
      : 'max-w-2xl'}"
  >
    <header class="flex shrink-0 items-center gap-2 px-4 pt-3 pb-2 sm:px-6">
      <h2 id={titleId} class="text-lg font-semibold sm:text-xl">{title}</h2>
      {@render actions?.()}
      <button
        type="button"
        class="icon-button ml-auto shrink-0"
        aria-label="Close dialog"
        disabled={busy}
        onclick={dismiss}><X class="size-5" aria-hidden="true" /></button
      >
    </header>
    <div class="min-h-0 overflow-y-auto overscroll-none px-4 pt-1 pb-4 sm:px-6 sm:pb-6">
      {@render children()}
    </div>
  </div>
</div>
