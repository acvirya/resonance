<script lang="ts">
  import '../app.css';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import PlayerBar from '$lib/components/PlayerBar.svelte';

  let { children } = $props();
</script>

<!-- Container Layar Penuh Aplikasi Desktop (Dikunci, tidak scroll secara global) -->
<div
  class="flex h-screen w-screen flex-col overflow-hidden bg-zinc-950 font-sans text-zinc-100 antialiased selection:bg-emerald-500/30"
>
  <!-- Area Tengah: Sidebar (Kiri) + Main Content (Kanan) -->
  <div class="flex flex-1 overflow-hidden">
    <!-- 1. Sidebar -->
    <Sidebar />

    <!-- 2. Main Content Viewport (Hanya area ini yang boleh scroll vertikal) -->
    <main
      class="flex flex-1 flex-col overflow-y-auto bg-gradient-to-b from-zinc-900/40 to-zinc-950 p-8"
    >
      {@render children()}
    </main>
  </div>

  <!-- 3. Persistent Bottom Player Bar -->
  <PlayerBar />
</div>
