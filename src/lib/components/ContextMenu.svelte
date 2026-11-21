<script lang="ts">
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import PlaylistPicker from './PlaylistPicker.svelte';
  import { ChevronRight } from 'lucide-svelte';
  import type { Track } from '$lib/types/music';
  import { toasts } from '$lib/stores/toasts.svelte';
  let selected = $state<{
    tracks: Track[];
    batch: boolean;
    anchor: HTMLElement;
    focus: boolean;
  } | null>(null);
  $effect(() => {
    if (!contextMenu.isOpen) selected = null;
  });
  function back() {
    const anchor = selected?.anchor;
    selected = null;
    anchor?.focus({ preventScroll: true });
  }

  let menuElement = $state<HTMLElement | null>(null);
  let adjustedX = $state(0);
  let adjustedY = $state(0);

  $effect(() => {
    if (!contextMenu.isOpen || !menuElement) return;
    const menu = menuElement;
    const previous = document.activeElement;
    menu.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus({ preventScroll: true });
    return () => {
      const active = document.activeElement;
      if (
        (active === document.body || menu.contains(active)) &&
        previous instanceof HTMLElement &&
        previous.isConnected
      )
        previous.focus({ preventScroll: true });
    };
  });
  function keydown(event: KeyboardEvent) {
    event.stopPropagation();
    if (event.key === 'Escape' || event.key === 'Tab') {
      contextMenu.close();
      return;
    }
    const buttons = [...menuElement!.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
    if (!buttons.length) return;
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const item = contextMenu.items[Number(buttons[index]?.dataset.menuIndex)];
    if (event.key === 'ArrowRight' && (item?.playlistTrack || item?.playlistTracks)) {
      event.preventDefault();
      selected = {
        tracks: item.playlistTracks ?? [item.playlistTrack!],
        batch: !!item.playlistTracks,
        anchor: buttons[index],
        focus: true,
      };
      return;
    }
    const next =
      event.key === 'ArrowDown'
        ? (index + 1) % buttons.length
        : event.key === 'ArrowUp'
          ? (index - 1 + buttons.length) % buttons.length
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? buttons.length - 1
              : null;
    if (next !== null) {
      event.preventDefault();
      buttons[next]?.focus();
    }
  }

  // Koreksi posisi agar menu tidak pernah terpotong di tepi kanan/bawah layar
  $effect(() => {
    if (contextMenu.isOpen && menuElement) {
      const rect = menuElement.getBoundingClientRect();
      const padding = 8;
      let newX = contextMenu.x;
      let newY = contextMenu.y;

      if (newX + rect.width > window.innerWidth - padding) {
        newX = Math.max(padding, window.innerWidth - rect.width - padding);
      }
      if (newY + rect.height > window.innerHeight - padding) {
        newY = Math.max(padding, window.innerHeight - rect.height - padding);
      }

      adjustedX = newX;
      adjustedY = newY;
    }
  });
</script>

{#if contextMenu.isOpen}
  <div
    bind:this={menuElement}
    role="menu"
    tabindex="-1"
    class="fixed z-50 max-h-[calc(100dvh-16px)] w-64 max-w-[calc(100vw-16px)] overflow-y-auto rounded-xl border border-zinc-700/80 bg-zinc-900 p-1.5 shadow-2xl shadow-black/70 select-none"
    style="left: {adjustedX || contextMenu.x}px; top: {adjustedY || contextMenu.y}px;"
    onclick={(e) => e.stopPropagation()}
    onkeydown={keydown}
    oncontextmenu={(e) => {
      e.preventDefault();
      e.stopPropagation();
    }}
  >
    {#each contextMenu.items as item, index}
      <button
        type="button"
        role="menuitem"
        data-menu-index={index}
        disabled={item.disabled}
        aria-haspopup={item.playlistTrack || item.playlistTracks ? 'menu' : undefined}
        aria-expanded={item.playlistTrack || item.playlistTracks ? !!selected : undefined}
        onpointerenter={(e) => {
          if (
            (item.playlistTrack || item.playlistTracks) &&
            !selected &&
            e.pointerType === 'mouse' &&
            window.innerWidth >= 640
          )
            selected = {
              tracks: item.playlistTracks ?? [item.playlistTrack!],
              batch: !!item.playlistTracks,
              anchor: e.currentTarget,
              focus: false,
            };
        }}
        onclick={(e) => {
          if (item.disabled) return;
          if (item.playlistTrack || item.playlistTracks) {
            selected = {
              tracks: item.playlistTracks ?? [item.playlistTrack!],
              batch: !!item.playlistTracks,
              anchor: e.currentTarget,
              focus: true,
            };
            return;
          }
          try {
            item.action();
          } catch (error) {
            toasts.show(error);
          }
          contextMenu.close();
        }}
        class={`flex min-h-11 w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-xs font-medium transition-colors ${
          item.danger
            ? 'text-rose-400 hover:bg-rose-500/10 hover:text-rose-300'
            : 'text-zinc-200 hover:bg-zinc-800 hover:text-white'
        }`}
      >
        {#if item.icon}
          {@const Icon = item.icon}
          <Icon class="h-4 w-4 shrink-0" strokeWidth={1.8} />
        {/if}
        <span class="min-w-0 break-words">{item.label}</span>
        {#if item.playlistTrack || item.playlistTracks}<ChevronRight class="ml-auto h-4 w-4" />{/if}
      </button>
    {/each}
  </div>
  {#if selected}{#key selected}<PlaylistPicker
        track={selected.batch ? undefined : selected.tracks[0]}
        tracks={selected.batch ? selected.tracks : undefined}
        anchor={selected.anchor}
        autofocus={selected.focus}
        onback={back}
      />{/key}{/if}
{/if}
