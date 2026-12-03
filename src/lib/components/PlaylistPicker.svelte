<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { Plus, ArrowLeft, Check, Search } from 'lucide-svelte';
  import { playlists } from '$lib/stores/playlists.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { Track } from '$lib/types/music';
  let {
    tracks,
    anchor,
    autofocus = true,
    onback,
    onpointerenter,
    onpointerleave,
  }: {
    tracks: Track[];
    anchor: HTMLElement;
    autofocus?: boolean;
    onback: () => void;
    onpointerenter: (event: PointerEvent) => void;
    onpointerleave: (event: PointerEvent) => void;
  } = $props();
  let membership = $state.raw<Set<string> | null>(null);
  let readFailed = $state(false);
  let retry = $state(0);
  $effect(() => {
    playlists.revision;
    retry;
    let active = true;
    membership = null;
    readFailed = false;
    void playlists
      .containingPlaylists(tracks)
      .then((result) => {
        if (active) membership = result;
      })
      .catch((error) => {
        if (active) {
          readFailed = true;
          toasts.show(error);
        }
      });
    return () => {
      active = false;
    };
  });
  let saving = $state(false);
  let search = $state(''),
    name = $state(''),
    creating = $state(false);
  let panel: HTMLDivElement;
  let x = $state(8),
    y = $state(8),
    width = $state(300),
    height = $state(400);
  const filtered = $derived(
    playlists.items.filter((p) =>
      p.name.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase()),
    ),
  );
  onMount(() => {
    const rect = anchor.getBoundingClientRect();
    width = Math.min(300, window.innerWidth - 16);
    height = Math.min(440, window.innerHeight - 16);
    const parent = anchor.closest('[role="menu"]')!.getBoundingClientRect();
    x =
      parent.right + width + 4 <= window.innerWidth - 8
        ? parent.right + 4
        : parent.left - width - 4 >= 8
          ? parent.left - width - 4
          : Math.max(8, Math.min(parent.left, window.innerWidth - width - 8));
    y = Math.max(8, Math.min(rect.top, window.innerHeight - height - 8));
    if (autofocus) panel.querySelector('input')?.focus({ preventScroll: true });
  });
  async function create() {
    if (saving) return;
    saving = true;
    try {
      await playlists.changeTracks(tracks, 'playlist-add', undefined, name);
      creating = false;
      name = '';
      search = '';
      await tick();
      panel.querySelector('input')?.focus({ preventScroll: true });
    } catch (error) {
      toasts.show(error);
    } finally {
      saving = false;
    }
  }
  function keydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === 'Escape' || (e.key === 'ArrowLeft' && !(e.target instanceof HTMLInputElement))) {
      e.preventDefault();
      onback();
      return;
    }
    if (e.key === 'Tab') {
      const controls = [...panel.querySelectorAll<HTMLElement>('button:enabled,input:enabled')];
      if (e.shiftKey && document.activeElement === controls[0]) {
        e.preventDefault();
        controls.at(-1)?.focus();
      } else if (!e.shiftKey && document.activeElement === controls.at(-1)) {
        e.preventDefault();
        controls[0]?.focus();
      }
    }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      const controls = [...panel.querySelectorAll<HTMLElement>('button:enabled,input:enabled')];
      const index = controls.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      controls[
        (index + (e.key === 'ArrowDown' ? 1 : -1) + controls.length) % controls.length
      ]?.focus();
    }
  }
</script>

<div
  bind:this={panel}
  data-track-selection-menu
  role="menu"
  aria-label="Add to playlist"
  tabindex="-1"
  onkeydown={keydown}
  {onpointerenter}
  {onpointerleave}
  onclick={(e) => e.stopPropagation()}
  oncontextmenu={(e) => {
    e.preventDefault();
    e.stopPropagation();
  }}
  class="fixed z-[60] flex flex-col overflow-hidden rounded-xl border border-zinc-700 bg-zinc-900 p-2 shadow-2xl"
  style:left={`${x}px`}
  style:top={`${y}px`}
  style:width={`${width}px`}
  style:max-height={`${height}px`}
>
  <div class="mb-2 flex items-center gap-1">
    <button class="icon-button shrink-0" aria-label="Back to track actions" onclick={onback}
      ><ArrowLeft class="h-4 w-4" /></button
    ><span class="text-sm font-semibold">Add to playlist</span>
  </div>
  <div class="relative mb-2">
    <Search class="pointer-events-none absolute top-3.5 left-3 h-4 w-4 text-zinc-500" /><input
      class="field pl-9 text-sm"
      aria-label="Search destination playlists"
      placeholder="Search playlists…"
      bind:value={search}
    />
  </div>
  <button
    class="flex min-h-11 shrink-0 items-center gap-2 rounded-lg px-3 text-sm text-emerald-400 hover:bg-zinc-800"
    onclick={() => (creating = !creating)}><Plus class="h-4 w-4" />New playlist</button
  >
  {#if creating}<form
      class="flex shrink-0 gap-2 p-1"
      onsubmit={(e) => {
        e.preventDefault();
        create();
      }}
    >
      <input
        class="field min-w-0 text-sm"
        aria-label="New playlist name"
        placeholder="Playlist name"
        required
        maxlength="200"
        bind:value={name}
      /><button
        class="icon-button shrink-0"
        disabled={saving}
        aria-label="Create playlist and add track"><Check class="h-4 w-4" /></button
      >
    </form>{/if}
  <div class="min-h-0 overflow-y-auto border-t border-zinc-800 pt-1">
    {#if readFailed}<button class="button-secondary" onclick={() => retry++}
        >Retry loading playlists</button
      >{/if}
    {#each filtered as playlist (playlist.id)}
      {@const checked = membership?.has(playlist.id) ?? false}
      <button
        role="menuitemcheckbox"
        aria-checked={checked}
        class="flex min-h-11 w-full items-center gap-3 rounded-lg px-3 text-left text-sm hover:bg-zinc-800"
        disabled={saving || membership === null}
        onclick={async () => {
          saving = true;
          try {
            await playlists.changeTracks(
              tracks,
              checked ? 'playlist-remove' : 'playlist-add',
              playlist.id,
            );
          } catch (error) {
            toasts.show(error);
          } finally {
            saving = false;
          }
        }}
        ><span
          class="flex h-4 w-4 shrink-0 items-center justify-center rounded border"
          class:border-emerald-400={checked}
          class:bg-emerald-400={checked}
          >{#if checked}<Check class="h-3 w-3 text-zinc-950" />{/if}</span
        ><span class="truncate">{playlist.name}</span></button
      >
    {:else}<p class="p-3 text-xs text-zinc-500">No matching playlists.</p>{/each}
  </div>
</div>
