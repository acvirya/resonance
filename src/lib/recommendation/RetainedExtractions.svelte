<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import Modal from '$lib/components/Modal.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';

  type Extraction = { id: string; title: string; artist: string; expires: number | null };
  type Page = { items: Extraction[]; nextCursor: string | null };

  let items = $state.raw<Extraction[]>([]);
  let nextCursor = $state<string | null>(null);
  let loading = $state(false);
  let loaded = $state(false);
  let deleting = $state(false);
  let confirmation = $state<Extraction | 'all' | null>(null);
  const descriptionId = $props.id();
  const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

  onMount(() => { void load(); });

  async function load(after: string | null = null) {
    if (loading) return;
    loading = true;
    try {
      const page = await invoke<Page>('recommendation_retained_extractions', { after });
      items = after ? [...items, ...page.items] : page.items;
      nextCursor = page.nextCursor;
      loaded = true;
    } catch (error) {
      toasts.show(error);
    } finally {
      loading = false;
    }
  }

  async function remove() {
    const target = confirmation;
    if (!target || deleting) return;
    deleting = true;
    try {
      await invoke('recommendation_delete_retained_extractions', { id: target === 'all' ? null : target.id });
      if (target === 'all') {
        items = [];
        nextCursor = null;
        await load();
      } else {
        items = items.filter((item) => item.id !== target.id);
        if (!items.length && nextCursor) await load(nextCursor);
      }
      confirmation = null;
    } catch (error) {
      toasts.show(error);
    } finally {
      deleting = false;
    }
  }
</script>

<section class="panel space-y-3" aria-label="Extractions outside Collections">
  <div class="flex flex-wrap items-start justify-between gap-2">
    <div>
      <h3 class="text-sm font-semibold">Extractions outside Collections</h3>
      <p class="mt-1 text-sm text-zinc-400">See when these audio characteristics expire or delete them early.</p>
    </div>
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={loading || deleting} onclick={() => void load()}>Refresh</button>
      <button class="button-secondary" disabled={loading || deleting || !items.length}
        onclick={() => { confirmation = 'all'; }}>Delete all</button>
    </div>
  </div>
  {#if items.length}
    <ul class="divide-y divide-zinc-800">
      {#each items as item (item.id)}
        <li class="flex flex-wrap items-center justify-between gap-2 py-2 text-sm">
          <div class="min-w-0 grow">
            <p class="break-words font-medium">{item.title}</p>
            <p class="break-words text-xs text-zinc-400">{item.artist || 'Unknown Artist'}</p>
            <p class="text-xs text-zinc-400">
              {#if item.expires !== null}
                Expires <time datetime={new Date(item.expires).toISOString()}>{dateFormat.format(item.expires)}</time>
              {:else}
                Expiry pending
              {/if}
            </p>
          </div>
          <button class="button-secondary" aria-label={`Delete extraction for ${item.title}`}
            disabled={loading || deleting} onclick={() => { confirmation = item; }}>Delete</button>
        </li>
      {/each}
    </ul>
  {:else if !loading}
    <p class="text-sm text-zinc-400">{loaded ? 'No saved extractions outside Collections.' : 'Could not load saved extractions.'}</p>
  {/if}
  {#if loading}<p class="text-sm text-zinc-400" role="status">Loading extractions…</p>{/if}
  {#if nextCursor}
    <button class="button-secondary" disabled={loading || deleting} onclick={() => void load(nextCursor)}>Load more extractions</button>
  {/if}
</section>

{#if confirmation}
  <Modal title={confirmation === 'all' ? 'Delete all extractions outside Collections?' : 'Delete this extraction?'}
    {descriptionId} busy={deleting} onclose={() => { confirmation = null; }}>
    <div class="space-y-4">
      {#if confirmation !== 'all'}<p class="break-words text-sm font-semibold">{confirmation.title}</p>{/if}
      <p id={descriptionId} class="text-sm text-zinc-400">
        This permanently removes the saved audio characteristics. Audio files stay on your device.
        A track becomes eligible for extraction again when you add it to Collections.
      </p>
      <div class="flex flex-wrap justify-end gap-2">
        <button class="button-secondary" data-initial-focus disabled={deleting}
          onclick={() => { confirmation = null; }}>Cancel</button>
        <button class="button-secondary border-rose-500/40 text-rose-400 hover:bg-rose-500/10"
          disabled={deleting} onclick={() => void remove()}>{deleting ? 'Deleting…' : 'Delete extractions'}</button>
      </div>
    </div>
  </Modal>
{/if}
