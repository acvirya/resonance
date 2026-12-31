import { invoke, isTauri } from '@tauri-apps/api/core';
import { toasts } from './toasts.svelte';

export interface Change {
  id: string;
  label: string;
  created: number;
  undo?: () => void | Promise<unknown>;
  scope?: symbol;
}
const lifetime = 24 * 60 * 60 * 1000;
// Each source supplies a stack. Only compare the two heads because the clock
// can move backwards and native Undo only accepts the latest committed ID.
function mergeHistory(current: Change[], native: Change[]): Change[] {
  const cutoff = Date.now() - lifetime;
  const session = current.filter((entry) => entry.undo && entry.created >= cutoff);
  const persisted = native.filter((entry) => entry.created >= cutoff);
  const merged: Change[] = [];
  let local = 0;
  let remote = 0;
  while (merged.length < 50 && (local < session.length || remote < persisted.length)) {
    if (!persisted[remote] || session[local]?.created >= persisted[remote].created) {
      merged.push(session[local++]);
    } else {
      merged.push(persisted[remote++]);
    }
  }
  return merged;
}

/** Explicit commands opt in here; playback and automatic enrichment never record history. */
export class UndoStore {
  entries = $state.raw<Change[]>([]);
  busy = $state(false);
  private invokingInverse = false;
  private refreshRevision = 0;
  get latest(): Change | undefined {
    return this.entries.find((entry) => entry.created >= Date.now() - lifetime);
  }
  discard(scope: symbol): void {
    this.entries = this.entries.filter((entry) => entry.scope !== scope);
  }
  record(label: string, action: Change['undo'], scope?: symbol): void {
    if (this.invokingInverse) return;
    this.entries = [
      { id: crypto.randomUUID(), label, created: Date.now(), undo: action, scope },
      ...this.entries,
    ].slice(0, 50);
  }
  private runInverse(action: NonNullable<Change['undo']>) {
    // Suppress recursive commands on this call stack. User input can resume
    // while the returned promise, native writes or view refreshes are pending.
    this.invokingInverse = true;
    try {
      return action();
    } finally {
      this.invokingInverse = false;
    }
  }
  async refresh(): Promise<void> {
    if (!isTauri()) return;
    const revision = ++this.refreshRevision;
    try {
      const native = await invoke<Change[]>('undo_history');
      if (revision !== this.refreshRevision) return;
      this.entries = mergeHistory(this.entries, native ?? []);
    } catch (error) {
      if (revision === this.refreshRevision)
        toasts.show(`Could not load Undo history: ${String(error)}`);
    }
  }
  async undo(): Promise<void> {
    const change = this.latest;
    if (!change || this.busy) return;
    this.busy = true;
    try {
      let membershipChanged = false;
      if (change.undo) await this.runInverse(change.undo);
      else {
        const { downloads } = await import('$lib/downloads/downloads.svelte');
        const effects = await downloads.undoSelection(change.id, () =>
          invoke<{ membershipChanged: boolean }>('undo_change', { id: change.id }),
        );
        membershipChanged = effects?.membershipChanged;
        await downloads.restoreCancelledSelection(change.id);
      }
      this.entries = this.entries.filter((entry) => entry.id !== change.id);
      await this.refresh();
      if (!change.undo) {
        const { refreshCatalogue } = await import('$lib/services/catalogue');
        // The inverse is already committed. A failed view read must not leave
        // automatic downloads following the old collection membership.
        await refreshCatalogue().catch((error) => {
          toasts.show(`Could not refresh catalogue after Undo: ${String(error)}`);
        });
        if (membershipChanged) {
          const { downloads } = await import('$lib/downloads/downloads.svelte');
          await downloads.refreshAutomaticMembership({ resumeInterrupted: false });
        }
      }
      toasts.show(`Undo ${change.label}`, 'info');
    } catch (error) {
      toasts.show(error);
      await this.refresh();
    } finally {
      this.busy = false;
    }
  }
}
export const undo = new UndoStore();
