<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { UserRound } from 'lucide-svelte';
  import ArtworkImage from '$lib/components/ArtworkImage.svelte';
  import { watchAvatar } from './avatars';

  let { subscriptionId, avatarUrl, large = false }: {
    subscriptionId?: string;
    avatarUrl?: string | null;
    large?: boolean;
  } = $props();

  let element: HTMLSpanElement;
  let saved = $state<string | null>(null);

  $effect(() => {
    const id = subscriptionId;
    saved = null;
    if (!id || !isTauri()) return;
    let active = true;
    let stop: (() => void) | undefined;
    const observer = new IntersectionObserver(([entry]) => {
      if (!active) return;
      if (entry.isIntersecting) {
        stop ??= watchAvatar(id, (url) => { saved = url; });
      } else {
        stop?.();
        stop = undefined;
        saved = null;
      }
    }, { rootMargin: '150px' });
    observer.observe(element);
    return () => {
      active = false;
      observer.disconnect();
      stop?.();
    };
  });
</script>

<span bind:this={element}
  class="flex shrink-0 items-center justify-center overflow-hidden rounded-full bg-zinc-800 text-zinc-400 {large ? 'size-11' : 'size-9'}">
  <ArtworkImage sources={[saved, avatarUrl]} alt="">
    <UserRound class="size-5" aria-hidden="true" />
  </ArtworkImage>
</span>
