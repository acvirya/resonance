import type { Component, ComponentType } from 'svelte';

export interface ContextMenuItem {
  label: string;
  icon?: Component<any> | ComponentType<any>;
  action: () => void;
  danger?: boolean;
}

export class ContextMenuStore {
  isOpen = $state(false);
  x = $state(0);
  y = $state(0);
  items = $state<ContextMenuItem[]>([]);

  open(event: MouseEvent, items: ContextMenuItem[]): void {
    event.preventDefault();
    event.stopPropagation();

    this.x = event.clientX;
    this.y = event.clientY;
    this.items = items;
    this.isOpen = true;
  }

  close(): void {
    this.isOpen = false;
    this.items = [];
  }
}

export const contextMenu = new ContextMenuStore();
