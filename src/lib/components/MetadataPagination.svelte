<script lang="ts">
  import { metadataPageSize } from '$lib/services/metadata-ai';

  let {
    offset,
    total,
    busy,
    onchange,
  }: {
    offset: number;
    total: number;
    busy: boolean;
    onchange: (offset: number) => void;
  } = $props();
</script>

{#if total > metadataPageSize || offset}
  <nav
    aria-label="Metadata pages"
    class="flex flex-wrap items-center justify-between gap-3 text-sm text-zinc-400"
  >
    <span>{Math.min(offset + 1, total)}–{Math.min(offset + metadataPageSize, total)} / {total}</span
    >
    <div class="flex flex-wrap gap-2">
      <button
        class="button-secondary"
        disabled={busy || offset === 0}
        onclick={() => onchange(Math.max(0, offset - metadataPageSize))}>Previous page</button
      >
      <button
        class="button-secondary"
        disabled={busy || offset + metadataPageSize >= total}
        onclick={() => onchange(offset + metadataPageSize)}>Next page</button
      >
    </div>
  </nav>
{/if}
