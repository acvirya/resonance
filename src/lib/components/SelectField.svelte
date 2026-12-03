<script lang="ts">
  import { ChevronDown, Check } from 'lucide-svelte';
  import { tick } from 'svelte';
  let {
    value,
    label,
    options,
    onchange,
    id,
    descriptionId,
    disabled = false,
  }: {
    value: string;
    label: string;
    options: { value: string; label: string }[];
    onchange: (value: string) => void;
    id?: string;
    descriptionId?: string;
    disabled?: boolean;
  } = $props();
  let expanded = $state(false);
  let trigger: HTMLButtonElement;
  let list = $state<HTMLDivElement>(null!);
  let anchorTop = 0;
  let x = $state(0),
    y = $state(0),
    width = $state(0),
    height = $state(240);
  async function open() {
    if (disabled) return;
    const rect = trigger.getBoundingClientRect();
    anchorTop = rect.top;
    width = Math.min(Math.max(rect.width, 180), window.innerWidth - 24);
    x = Math.max(12, Math.min(rect.left, window.innerWidth - width - 12));
    height = Math.min(240, Math.max(window.innerHeight - rect.bottom - 16, rect.top - 16));
    y =
      window.innerHeight - rect.bottom >= Math.min(options.length * 44 + 8, 240)
        ? rect.bottom + 4
        : Math.max(8, rect.top - Math.min(options.length * 44 + 8, height) - 4);
    expanded = true;
    await tick();
    list?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus({ preventScroll: true });
  }
  function close() {
    expanded = false;
  }
  function keydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
      trigger.focus();
    }
    if (e.key === 'Tab') close();
    const controls = [...list.querySelectorAll<HTMLElement>('[role="option"]')];
    const index = controls.indexOf(document.activeElement as HTMLElement);
    const next =
      e.key === 'ArrowDown'
        ? (index + 1) % controls.length
        : e.key === 'ArrowUp'
          ? (index - 1 + controls.length) % controls.length
          : e.key === 'Home'
            ? 0
            : e.key === 'End'
              ? controls.length - 1
              : -1;
    if (next >= 0) {
      e.preventDefault();
      controls[next]?.focus({ preventScroll: true });
    }
  }
</script>

<svelte:window
  onclick={(e) => {
    if (!trigger?.contains(e.target as Node) && !list?.contains(e.target as Node)) close();
  }}
  onresize={close}
  onscrollcapture={(e) => {
    if (
      expanded &&
      !list?.contains(e.target as Node) &&
      Math.abs(trigger.getBoundingClientRect().top - anchorTop) > 1
    )
      close();
  }}
/>
<button
  bind:this={trigger}
  type="button"
  {id}
  {disabled}
  aria-label={label}
  aria-describedby={descriptionId}
  aria-haspopup="listbox"
  aria-expanded={expanded}
  class="field flex min-w-0 items-center justify-between gap-3 text-left text-sm enabled:hover:border-zinc-500 disabled:opacity-65"
  onclick={() => (expanded ? close() : void open())}
  onkeydown={(e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      void open();
    }
  }}
>
  <span class="truncate">{options.find((o) => o.value === value)?.label ?? value}</span><ChevronDown
    class="h-4 w-4 shrink-0 text-zinc-400"
  />
</button>
{#if expanded}
  <div
    bind:this={list}
    role="listbox"
    aria-label={label}
    tabindex="-1"
    onkeydown={keydown}
    class="fixed z-[80] overflow-y-auto rounded-xl border border-zinc-700 bg-zinc-900 p-1 shadow-2xl"
    style:left={`${x}px`}
    style:top={`${y}px`}
    style:width={`${width}px`}
    style:max-height={`${height}px`}
  >
    {#each options as option}
      <button
        type="button"
        role="option"
        aria-selected={value === option.value}
        class="flex min-h-11 w-full items-center justify-between gap-3 rounded-lg px-3 text-left text-sm hover:bg-zinc-800 focus:bg-zinc-800"
        onclick={() => {
          onchange(option.value);
          close();
          trigger.focus();
        }}
        >{option.label}{#if value === option.value}<Check
            class="h-4 w-4 text-emerald-400"
          />{/if}</button
      >
    {/each}
  </div>
{/if}
