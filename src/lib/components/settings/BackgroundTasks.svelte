
<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { slotLabels, tasks, type Task } from '$lib/stores/tasks.svelte';
  import SettingsSection from './SettingsSection.svelte';

  let history = $state.raw<Task[]>([]);
  const recent = $derived.by(() => {
    // The two IPC reads can straddle a task finishing.
    const activeIds = new Set(tasks.active.map(task => task.id));
    return history.filter(task => !activeIds.has(task.id));
  });
  let unavailable = $state(false);
  let pending = false;
  let requested = -1;

  async function refresh(revision: number) {
    requested = revision;
    if (pending) return;
    pending = true;
    try {
      history = await invoke<Task[]>('task_history');
      unavailable = false;
    } catch {
      unavailable = true;
    } finally {
      pending = false;
      if (requested !== revision) void refresh(requested);
    }
  }

  $effect(() => {
    const revision = tasks.revision;
    const timer = setTimeout(() => void refresh(revision), 250);
    return () => clearTimeout(timer);
  });
</script>

{#snippet rows(items: readonly Task[])}
  {#if items.length === 0}
    <p class="text-sm text-zinc-400">No tasks.</p>
  {:else}
    <ul class="divide-y divide-zinc-800">
      {#each items as task (task.id)}
        <li class="space-y-1 py-3 text-sm">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-medium">#{task.id} {task.kind.replaceAll('_', ' ')}</span>
            <span class="capitalize" class:text-red-300={task.state === 'failed'}>
              {task.state}{task.percent == null ? '' : ' · ' + Math.round(task.percent) + '%'}
            </span>
          </div>
          <div class="flex flex-wrap gap-x-3 text-zinc-400">
            {#if task.slot}<span class="text-emerald-300">{slotLabels[task.slot]}</span>{/if}
            <span>{new Date(task.startedAt).toLocaleTimeString()}</span>
            {#if task.parentId}<span>Parent #{task.parentId}</span>{/if}
            {#if task.tracksCompleted}
              <span>{task.tracksCompleted} {task.tracksCompleted === 1 ? 'track' : 'tracks'} analysed</span>
            {/if}
            <span>{task.elapsedMs} ms elapsed</span>
            <span>{task.waitMs} ms waiting</span>
            {#if task.reason || task.lastWait}
              <span>{task.reason ? 'Waiting for' : 'Last wait'} · {(task.reason ?? task.lastWait)?.replaceAll('_', ' ')}</span>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

<SettingsSection target="active" title="Active tasks" description="Times update when a task changes state or reports progress.">
  {@render rows(tasks.active)}
</SettingsSection>
<SettingsSection target="recent" summary={recent.length + " tasks this session"} title="Recent tasks" description="Up to 200 tasks from this session. Ended means the task released its resources without reporting a result.">
  {#if unavailable}<p role="alert">Could not read task history.</p>{/if}
  {@render rows(recent)}
</SettingsSection>
