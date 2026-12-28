<script lang="ts">
  import type { Snippet } from 'svelte';

  import { ArrowLeft } from 'lucide-svelte';

  let { title, back, leading, trailing, children }: {
    title: string;
    back?: 'Library' | 'Settings';
    leading?: Snippet;
    trailing?: Snippet;
    children?: Snippet;
  } = $props();

  function measure(header: HTMLElement) {
    const content = header.parentElement!;
    const update = () => {
      content.style.setProperty(
        '--page-header-height',
        `${header.getBoundingClientRect().height}px`,
      );
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(header);
    return {
      destroy() {
        observer.disconnect();
        content.style.removeProperty('--page-header-height');
      },
    };
  }
</script>

<header
  class="page-header sticky top-0 z-30 flex flex-col gap-3 bg-zinc-950 py-3 sm:pt-4"
  use:measure
>
  <div class="flex min-h-8 min-w-0 items-center gap-2">
    {#if back}
      <a href={back === 'Library' ? '/library' : '/settings'} class="icon-button size-8 shrink-0" aria-label={"Back to " + back}>
        <ArrowLeft class="size-4" aria-hidden="true" />
      </a>
    {/if}
    {@render leading?.()}
    <h2 class="page-heading min-w-0 flex-1 truncate" {title}>{title}</h2>
    {@render trailing?.()}
  </div>
  {@render children?.()}
</header>
