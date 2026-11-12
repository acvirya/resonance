<script lang="ts">
  import { ChevronRight } from 'lucide-svelte';
  import { libraryNavigation } from '$lib/navigation';
</script>

<div class="page-content max-w-3xl">
  <header>
    <h2 class="page-heading">Library</h2>
    <p class="page-description">Semua musik yang Anda simpan dan dengarkan.</p>
  </header>
  <nav
    aria-label="Library categories"
    class="overflow-hidden rounded-2xl border border-zinc-800 bg-zinc-900/30"
  >
    {#each libraryNavigation as link}
      <a
        href={link.href}
        class="group flex min-h-20 items-center gap-4 border-b border-zinc-800/70 px-5 text-sm font-medium transition-colors last:border-0 hover:bg-zinc-800/60"
      >
        <span
          class="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-zinc-800/70 text-emerald-300"
          ><link.icon class="h-5 w-5" /></span
        >
        <span class="flex-1">{link.name}</span>
        <ChevronRight class="h-4 w-4 text-zinc-500 group-hover:text-zinc-200" />
      </a>
    {/each}
  </nav>
</div>
