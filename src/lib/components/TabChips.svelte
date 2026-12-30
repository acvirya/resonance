<script lang="ts" generics="T extends string">
  let { label, prefix, panel, tabs, selected, onselect }: {
    label: string;
    prefix: string;
    panel: string;
    tabs: readonly { id: T; label: string; count?: number }[];
    selected: T;
    onselect: (id: T) => void;
  } = $props();

  function navigate(event: KeyboardEvent, index: number) {
    const last = tabs.length - 1;
    let next: number;
    switch (event.key) {
      case 'Home': next = 0; break;
      case 'End': next = last; break;
      case 'ArrowLeft': next = index === 0 ? last : index - 1; break;
      case 'ArrowRight': next = index === last ? 0 : index + 1; break;
      default: return;
    }
    event.preventDefault();
    const id = tabs[next].id;
    onselect(id);
    document.getElementById(`${prefix}-tab-${id}`)?.focus();
  }
</script>

<div role="tablist" aria-label={label} class="flex flex-wrap gap-2">
  {#each tabs as item, index (item.id)}
    <button
      type="button"
      role="tab"
      id={`${prefix}-tab-${item.id}`}
      aria-controls={panel}
      aria-selected={selected === item.id}
      tabindex={selected === item.id ? 0 : -1}
      onkeydown={(event) => navigate(event, index)}
      onclick={() => onselect(item.id)}
      class="inline-flex min-h-11 items-center gap-2 rounded-lg border px-4 text-sm font-medium transition-colors {selected === item.id
        ? 'border-emerald-400/20 bg-emerald-400/15 text-emerald-300'
        : 'border-zinc-800 bg-zinc-900/50 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
    >
      {item.label}
      {#if item.count}
        <span aria-hidden="true" class="rounded-full bg-emerald-400/10 px-2 text-xs text-emerald-300">
          {item.count}
        </span>
      {/if}
    </button>
  {/each}
</div>
