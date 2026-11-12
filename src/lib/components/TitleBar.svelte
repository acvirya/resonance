<script lang="ts">
  import {
    Disc3,
    ChevronDown,
    Minus,
    Square,
    Copy,
    X,
    Minimize2,
    Expand,
    Undo2,
  } from 'lucide-svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import { desktop } from '$lib/stores/desktop.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';

  let menuButton: HTMLButtonElement;
  function switchMode() {
    void desktop.toggleMini();
  }
  const menuOpen = $derived(contextMenu.isOpen && contextMenu.items[0]?.action === switchMode);
  function openMenu(event: MouseEvent) {
    if (menuOpen && contextMenu.isOpen) {
      contextMenu.close();
      return;
    }
    contextMenu.open(event, [
      {
        label: desktop.mini ? 'Full player' : 'Mini player',
        icon: desktop.mini ? Expand : Minimize2,
        action: switchMode,
      },
      {
        label: undo.latest ? `Undo ${undo.latest.label}` : 'Undo',
        icon: Undo2,
        disabled: !undo.latest || undo.busy,
        action: () => void undo.undo(),
      },
    ]);
    const bounds = menuButton.getBoundingClientRect();
    contextMenu.x = bounds.left;
    contextMenu.y = bounds.bottom + 4;
  }
</script>

<header
  aria-label="Title bar"
  data-tauri-drag-region
  class="flex h-11 shrink-0 items-center border-b border-zinc-800/70 bg-zinc-950 select-none"
>
  <button
    bind:this={menuButton}
    type="button"
    aria-label="Resonance menu"
    aria-haspopup="menu"
    aria-expanded={menuOpen && contextMenu.isOpen}
    onclick={openMenu}
    onkeydown={(event) => {
      if (event.key === 'ArrowDown') {
        event.preventDefault();
        menuButton.click();
      }
    }}
    class="ml-1 flex h-9 shrink-0 items-center gap-2 rounded-lg px-2 text-xs font-semibold tracking-tight text-zinc-200 transition-colors hover:bg-zinc-800/70 hover:text-white focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-emerald-400 sm:ml-2 sm:px-3"
  >
    <span
      class="flex h-6 w-6 items-center justify-center rounded-lg bg-linear-to-br from-emerald-400 to-cyan-400 text-zinc-950"
      ><Disc3 class="h-4 w-4" /></span
    >
    <span>Resonance</span><ChevronDown class="h-3 w-3 text-zinc-500" />
  </button>
  <div data-tauri-drag-region class="h-full min-w-0 flex-1"></div>
  <div class="flex h-full shrink-0">
    <button
      type="button"
      aria-label="Minimize"
      title="Minimize"
      onclick={() => void desktop.windowAction('minimize')}
      class="window-control"><Minus class="h-4 w-4" /></button
    >
    <button
      type="button"
      aria-label={desktop.maximized ? 'Restore window' : 'Maximize'}
      title={desktop.maximized ? 'Restore window' : 'Maximize'}
      onclick={() => void desktop.windowAction('toggleMaximize')}
      class="window-control"
      >{#if desktop.maximized}<Copy class="h-3.5 w-3.5" />{:else}<Square
          class="h-3.5 w-3.5"
        />{/if}</button
    >
    <button
      type="button"
      aria-label="Close"
      title="Close"
      onclick={() => void desktop.windowAction('close')}
      class="window-control close-control"><X class="h-4 w-4" /></button
    >
  </div>
</header>

<style>
  .window-control {
    display: flex;
    width: 44px;
    height: 44px;
    align-items: center;
    justify-content: center;
    color: var(--color-zinc-400);
    transition:
      background-color 120ms,
      color 120ms;
  }
  .window-control:hover {
    background: var(--color-zinc-800);
    color: white;
  }
  .close-control:hover {
    background: var(--color-rose-600);
    color: white;
  }
  .window-control:focus-visible {
    outline: 2px solid var(--color-emerald-400);
    outline-offset: -3px;
  }
</style>
