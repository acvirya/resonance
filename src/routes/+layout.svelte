<script lang="ts">
  import '../app.css';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import PlayerBar from '$lib/components/PlayerBar.svelte';
  import QueueDrawer from '$lib/components/QueueDrawer.svelte';
  import ContextMenu from '$lib/components/ContextMenu.svelte';
  import { queue } from '$lib/stores/queue.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';

  let { children } = $props();
</script>

<!-- Global Event Listener: Matikan klik kanan bawaan browser dan tutup custom menu saat klik sembarang tempat -->
<svelte:window
  oncontextmenu={(e) => {
    // Matikan menu default browser dan tutup context menu jika klik di area tidak valid
    e.preventDefault();
    contextMenu.close();
  }}
  onclick={() => contextMenu.close()}
  onkeydown={(e) => {
    if (e.key === 'Escape') contextMenu.close();
  }}
  onresize={() => contextMenu.close()}
/>

<div
  class="flex h-screen w-screen flex-col overflow-hidden bg-zinc-950 font-sans text-zinc-100 antialiased selection:bg-emerald-500/30"
>
  <div class="flex flex-1 overflow-hidden">
    <Sidebar />

    <main
      class="flex flex-1 flex-col overflow-y-auto bg-linear-to-b from-zinc-900/40 to-zinc-950 p-8"
      onscrollcapture={() => contextMenu.close()}
    >
      {@render children()}
    </main>

    {#if queue.isDrawerOpen}
      <QueueDrawer />
    {/if}
  </div>

  <PlayerBar />

  <!-- Mount Custom Context Menu -->
  <ContextMenu />
</div>
