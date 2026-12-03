<script lang="ts">
  let {
    label,
    description,
    kind,
    checked,
    disabled = false,
    onchange,
  }: {
    label: string;
    description: string;
    kind: 'switch' | 'checkbox';
    checked: boolean;
    disabled?: boolean;
    onchange: (event: Event & { currentTarget: HTMLInputElement }) => void;
  } = $props();
  const labelId = $props.id();
  const descriptionId = `${labelId}-description`;
</script>

<label
  class="grid min-h-11 grid-cols-[minmax(0,1fr)_auto] items-center gap-4 {disabled
    ? 'cursor-default opacity-65'
    : 'cursor-pointer'}"
>
  <span class="space-y-1">
    <span id={labelId} class="block text-sm font-medium text-zinc-100">{label}</span>
    <span id={descriptionId} class="block text-sm leading-relaxed text-zinc-400">{description}</span
    >
  </span>
  {#if kind === 'switch'}
    <span class="relative flex size-11 items-center justify-center">
      <input
        type="checkbox"
        role="switch"
        aria-labelledby={labelId}
        aria-describedby={descriptionId}
        class="peer cursor-inherit absolute inset-0 size-full opacity-0"
        {checked}
        {disabled}
        {onchange}
      />
      <span
        aria-hidden="true"
        class="pointer-events-none relative h-6 w-11 rounded-full border border-zinc-500 bg-zinc-800 transition-colors peer-checked:border-emerald-400 peer-checked:bg-emerald-400 peer-focus-visible:ring-2 peer-focus-visible:ring-emerald-300 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-zinc-950 after:absolute after:top-0.5 after:left-0.5 after:size-[18px] after:rounded-full after:bg-zinc-100 after:transition-transform peer-checked:after:translate-x-5 peer-checked:after:bg-zinc-950 motion-reduce:transition-none motion-reduce:after:transition-none forced-colors:border-[ButtonText] forced-colors:peer-checked:border-[Highlight] forced-colors:after:bg-[ButtonText] forced-colors:peer-checked:after:bg-[Highlight]"
      ></span>
    </span>
  {:else}
    <span class="flex size-11 items-center justify-center">
      <input
        type="checkbox"
        aria-labelledby={labelId}
        aria-describedby={descriptionId}
        class="cursor-inherit size-5 accent-emerald-400"
        {checked}
        {disabled}
        {onchange}
      />
    </span>
  {/if}
</label>
