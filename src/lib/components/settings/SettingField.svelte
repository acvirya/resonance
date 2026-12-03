<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    label,
    description,
    children,
  }: {
    label: string;
    description: string;
    children: Snippet<[string, string]>;
  } = $props();
  const controlId = $props.id();
  const descriptionId = `${controlId}-description`;
</script>

<div class="min-w-0 space-y-2">
  <div class="space-y-1">
    <label for={controlId} class="block text-sm font-medium text-zinc-100">{label}</label>
    <p id={descriptionId} class="text-sm leading-relaxed text-zinc-400">{description}</p>
  </div>
  {@render children(controlId, descriptionId)}
</div>
