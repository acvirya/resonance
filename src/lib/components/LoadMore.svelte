<script lang="ts">
  import { LoaderCircle } from 'lucide-svelte';

  let { loading, error, onclick }: { loading: boolean; error: string; onclick: () => void } =
    $props();
</script>

<div class="mt-3 flex flex-wrap items-center justify-center gap-3" aria-busy={loading}>
  {#if error}<p role="status" class="text-sm text-amber-300">{error}</p>{/if}
  <button type="button" class="button-secondary" disabled={loading} {onclick}>
    {#if loading}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
    {loading ? 'Loading more…' : error ? 'Retry loading more' : 'Load more'}
  </button>
</div>
