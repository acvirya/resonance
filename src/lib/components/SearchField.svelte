<script lang="ts">
  import { Search, X } from 'lucide-svelte';
  let {
    value = $bindable(''),
    label,
    placeholder = 'Title, artist, or album',
    maxlength,
    onclear,
    compact = false,
  }: {
    value?: string;
    label: string;
    placeholder?: string;
    maxlength?: number;
    compact?: boolean;
    onclear?: () => void;
  } = $props();
  let input: HTMLInputElement;
</script>

<div
  class="relative min-w-0 flex-1 rounded-xl border border-zinc-700/80 bg-zinc-900/80 transition-colors focus-within:border-emerald-400 focus-within:ring-2 focus-within:ring-emerald-400/15"
>
  <Search
    aria-hidden="true"
    class="pointer-events-none absolute top-1/2 left-4 size-4 -translate-y-1/2 text-zinc-400 {compact ? 'hidden sm:block' : ''}"
  />
  <input
    bind:this={input}
    type="search"
    bind:value
    aria-label={label}
    {placeholder}
    {maxlength}
    class="h-12 w-full min-w-0 rounded-xl bg-transparent pr-12 {compact ? 'pl-4 sm:pl-11' : 'pl-11'} text-sm text-white outline-none placeholder:text-zinc-500 focus-visible:outline-none [&::-webkit-search-cancel-button]:appearance-none"
  />
  {#if value}
    <button
      type="button"
      aria-label="Clear search"
      title="Clear search"
      onclick={() => {
        value = '';
        onclear?.();
        input.focus();
      }}
      class="icon-button absolute top-0.5 right-0.5"
    >
      <X class="h-4 w-4" />
    </button>
  {/if}
</div>
