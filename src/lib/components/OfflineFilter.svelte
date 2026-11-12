<script lang="ts">
  import { Check } from 'lucide-svelte';
  let { value = $bindable(false) }: { value?: boolean } = $props();
</script>

<button
  class="button-secondary self-start"
  class:text-emerald-300={value}
  aria-pressed={value}
  onclick={() => (value = !value)}><Check class="h-4 w-4" />Tersedia offline</button
>
