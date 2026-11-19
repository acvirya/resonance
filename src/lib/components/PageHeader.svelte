<script lang="ts">
  import type { Snippet } from 'svelte';

  let { title, leading, children }: { title: string; leading?: Snippet; children?: Snippet } =
    $props();

  function measure(header: HTMLElement) {
    const content = header.parentElement!;
    const update = () => {
      content.style.setProperty('--page-header-height', `${header.offsetHeight}px`);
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

<header class="sticky top-0 z-30 space-y-2 bg-zinc-950 pt-3 pb-2 sm:pt-4" use:measure>
  <div class="flex min-w-0 items-center gap-2">
    {@render leading?.()}
    <h2 class="page-heading min-w-0 truncate" {title}>{title}</h2>
  </div>
  {@render children?.()}
</header>
