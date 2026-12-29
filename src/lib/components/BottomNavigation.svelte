<script lang="ts">
  import { page } from '$app/state';
  import { primaryNavigation, isNavigationActive } from '$lib/navigation';
  import { getUiPlatform } from '$lib/platform';

  const mobile = getUiPlatform() === 'mobile';
</script>

<nav
  aria-label="Bottom navigation"
  class="grid shrink-0 grid-cols-4 border-t border-zinc-800 bg-zinc-950 px-2 pt-1 pb-[max(4px,env(safe-area-inset-bottom))] {mobile ? '' : 'md:hidden'}"
>
  {#each primaryNavigation as link}
    {@const active = isNavigationActive(page.url.pathname, link.href)}
    <a
      href={link.href}
      aria-label={link.name}
      aria-current={active ? 'page' : undefined}
      class="flex min-h-14 min-w-0 flex-col items-center justify-center gap-1 rounded-lg text-[11px] font-medium transition-colors {active
        ? 'text-emerald-300'
        : 'text-zinc-400 hover:bg-zinc-900 hover:text-white'}"
      ><span class="rounded-full px-4 py-1 {active ? 'bg-emerald-400/15' : ''}"><link.icon class="size-5" /></span><span>{link.name}</span></a
    >
  {/each}
</nav>
