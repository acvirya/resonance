<script lang="ts">
  import { contextMenu } from '$lib/stores/contextMenu.svelte';

  let menuElement = $state<HTMLElement | null>(null);
  let adjustedX = $state(0);
  let adjustedY = $state(0);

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
    class="fixed z-50 min-w-44 rounded-xl border border-zinc-800/90 bg-zinc-900/95 p-1.5 shadow-2xl shadow-black/90 backdrop-blur-2xl select-none"
    style="left: {adjustedX || contextMenu.x}px; top: {adjustedY || contextMenu.y}px;"
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => e.stopPropagation()}
    oncontextmenu={(e) => {
      e.preventDefault();
      e.stopPropagation();
    }}
  >
    {#each contextMenu.items as item}
      <button
        type="button"
        role="menuitem"
        onclick={() => {
          item.action();
          contextMenu.close();
        }}
        class={`flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors ${
          item.danger
            ? 'text-rose-400 hover:bg-rose-500/10 hover:text-rose-300'
            : 'text-zinc-200 hover:bg-zinc-800 hover:text-white'
        }`}
      >
        {#if item.icon}
          {@const Icon = item.icon}
          <Icon class="h-4 w-4 shrink-0" strokeWidth={1.8} />
        {/if}
        <span>{item.label}</span>
      </button>
    {/each}
  </div>
{/if}
