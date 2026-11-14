import type { Component, ComponentType } from 'svelte';
import type { Track } from '$lib/types/music';

export interface ContextMenuItem {
  label: string;
  icon?: Component<any> | ComponentType<any>;
  action: () => void;
  danger?: boolean;
  disabled?: boolean;
  playlistTrack?: Track;
  playlistTracks?: Track[];
}

export class ContextMenuStore {
  isOpen = $state(false);
  x = $state(0);
  y = $state(0);
  items = $state<ContextMenuItem[]>([]);
  private anchor: HTMLElement | null = null;
  private anchorTop = 0;
  private anchorLeft = 0;

  open(event: MouseEvent, items: ContextMenuItem[]): void {
    event.preventDefault();
    event.stopPropagation();

    this.anchor = event.currentTarget instanceof HTMLElement ? event.currentTarget : null;
    const bounds = this.anchor?.getBoundingClientRect();
    this.anchorTop = bounds?.top ?? 0;
    this.anchorLeft = bounds?.left ?? 0;

    const anchor =
      event.currentTarget instanceof HTMLElement && event.type === 'click' && event.detail === 0
        ? event.currentTarget.getBoundingClientRect()
        : null;
    this.x = anchor?.left ?? event.clientX;
    this.y = anchor?.bottom ?? event.clientY;
    this.items = items;
    this.isOpen = true;
  }

  close(): void {
    this.isOpen = false;
    this.items = [];
    this.anchor = null;
  }

  closeWithin(surface: HTMLElement): void {
    if (this.anchor && surface.contains(this.anchor)) this.close();
  }

  closeIfAnchorMoved(): void {
    if (!this.isOpen) return;
    const bounds = this.anchor?.getBoundingClientRect();
    if (
      !this.anchor?.isConnected ||
      !bounds ||
      bounds.top !== this.anchorTop ||
      bounds.left !== this.anchorLeft
    )
      this.close();
  }
}

export const contextMenu = new ContextMenuStore();
