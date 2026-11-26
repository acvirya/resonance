<script lang="ts">
  import { AlertCircle, Info, X } from 'lucide-svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
</script>

<div
  class="pointer-events-none fixed top-[calc(var(--chrome-top,44px)+20px)] right-4 z-[100] flex w-96 max-w-[calc(100vw-32px)] flex-col gap-2"
  aria-label="Notifications"
>
  {#each toasts.items as toast (toast.id)}
    <div
      role={toast.kind === 'error' ? 'alert' : 'status'}
      class="pointer-events-auto flex items-start gap-3 rounded-2xl border border-zinc-700 bg-zinc-900 p-3 shadow-2xl"
    >
      {#if toast.kind === 'error'}<AlertCircle
          class="mt-3 h-5 w-5 shrink-0 text-rose-400"
        />{:else}<Info class="mt-3 h-5 w-5 shrink-0 text-emerald-400" />{/if}
      <div class="min-w-0 flex-1">
        <p
          class="max-h-36 min-w-0 flex-1 overflow-y-auto py-3 text-sm break-words whitespace-pre-line"
        >
          {toast.message}
        </p>
        {#if toast.actions?.length}<div class="flex flex-wrap gap-2 pb-1">
            {#each toast.actions as action}<button
                class="button-secondary text-xs"
                onclick={() => {
                  toasts.dismiss(toast.id);
                  void action.run();
                }}>{action.label}</button
              >{/each}
          </div>{/if}
      </div>
      <button
        class="icon-button"
        aria-label="Dismiss notification"
        onclick={() => toasts.dismiss(toast.id)}><X class="h-4 w-4" /></button
      >
    </div>
  {/each}
</div>
