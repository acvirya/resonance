import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { TaskStore } from './tasks.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
vi.mock('$lib/services/error-log', () => ({ recordError: vi.fn() }));

it('reconciles task changes during a pending snapshot and ignores old notifications', async () => {
  const first = Promise.withResolvers<unknown>();
  const unlisten = vi.fn();
  vi.mocked(listen).mockResolvedValue(unlisten);
  vi.mocked(invoke).mockReturnValueOnce(first.promise).mockResolvedValueOnce({ revision: 4, active: [] });
  const store = new TaskStore();
  const stop = store.connect();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledOnce());
  const listener = vi.mocked(listen).mock.calls[0][1];
  listener({ event: 'tasks-changed', id: 1, payload: 4 });
  first.resolve({ revision: 1, active: [{ kind: 'sync.transfer', state: 'running' }] });
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  expect(store.isRunning('sync.transfer')).toBe(false);
  listener({ event: 'tasks-changed', id: 1, payload: 2 });
  expect(invoke).toHaveBeenCalledTimes(2);
  stop();
  expect(unlisten).toHaveBeenCalledOnce();
});

it('processes changes received during a failed read without polling a stale snapshot', async () => {
  const first = Promise.withResolvers<unknown>();
  vi.mocked(listen).mockResolvedValueOnce(vi.fn());
  vi.mocked(invoke).mockClear()
    .mockReturnValueOnce(first.promise)
    .mockResolvedValueOnce({ revision: 2, active: [] })
    .mockResolvedValueOnce({ revision: 3, active: [] });
  const store = new TaskStore();
  const stop = store.connect();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledOnce());
  const notify = vi.mocked(listen).mock.calls.at(-1)![1];
  notify({ event: 'tasks-changed', id: 1, payload: 3 });
  first.reject(new Error('temporary failure'));
  await vi.waitFor(() => expect(store.revision).toBe(2));
  expect(invoke).toHaveBeenCalledTimes(2);
  notify({ event: 'tasks-changed', id: 1, payload: 3 });
  await vi.waitFor(() => expect(store.revision).toBe(3));
  stop();
});

it('reads the current snapshot once a failed subscription recovers', async () => {
  vi.useFakeTimers();
  vi.mocked(listen).mockRejectedValueOnce(new Error('Not ready')).mockResolvedValueOnce(vi.fn());
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 9, active: [] });
  const store = new TaskStore();
  const stop = store.connect();
  try {
    await vi.advanceTimersByTimeAsync(1000);
    expect(store.revision).toBe(9);
    expect(invoke).toHaveBeenCalledOnce();
  } finally {
    stop();
    vi.useRealTimers();
  }
});

it('preserves the backend queue order after running tasks', async () => {
  vi.mocked(listen).mockResolvedValueOnce(vi.fn());
  const active = [
    { id: 4, slot: null, state: 'running' },
    { id: 3, slot: 'playback', state: 'waiting' },
    { id: 2, slot: 'explicit', state: 'waiting' },
    { id: 1, slot: 'youtubeAutomatic', state: 'waiting' },
    { id: 0, slot: 'youtubeAutomatic', state: 'waiting' },
  ];
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 1, active });
  const store = new TaskStore();
  const stop = store.connect();
  try {
    await vi.waitFor(() => expect(store.revision).toBe(1));
    expect(store.active.map(task => task.id)).toEqual([4, 3, 2, 1, 0]);
    expect(active[0].slot).toBeNull();
  } finally {
    stop();
  }
});

it('shows a paused transfer until the same task resumes', async () => {
  vi.mocked(listen).mockResolvedValueOnce(vi.fn());
  const task = { id: 1, kind: 'youtube.download', state: 'waiting', reason: 'higher_priority' };
  vi.mocked(invoke)
    .mockResolvedValueOnce({ revision: 1, active: [task] })
    .mockResolvedValueOnce({ revision: 2, active: [{ ...task, state: 'running', reason: null }] });
  const store = new TaskStore();
  const stop = store.connect();
  await vi.waitFor(() => expect(store.active[0]?.reason).toBe('higher_priority'));
  expect(store.isRunning(task.kind)).toBe(false);
  const notify = vi.mocked(listen).mock.calls.at(-1)![1];
  notify({ event: 'tasks-changed', id: 1, payload: 2 });
  await vi.waitFor(() => expect(store.isRunning(task.kind)).toBe(true));
  expect(store.active[0].reason).toBeNull();
  stop();
});

it('recovers a lost final snapshot and cancels retries on disposal', async () => {
  vi.useFakeTimers();
  vi.mocked(listen).mockResolvedValueOnce(vi.fn());
  vi.mocked(invoke).mockClear()
    .mockResolvedValueOnce({ revision: 1, active: [{ kind: 'sync.transfer', state: 'running' }] })
    .mockRejectedValueOnce(new Error('Busy'))
    .mockResolvedValueOnce({ revision: 2, active: [] })
    .mockRejectedValueOnce(new Error('Disconnected'));
  const store = new TaskStore();
  const stop = store.connect();
  try {
    await vi.advanceTimersByTimeAsync(0);
    const notify = vi.mocked(listen).mock.calls.at(-1)![1];
    notify({ event: 'tasks-changed', id: 1, payload: 2 });
    await vi.advanceTimersByTimeAsync(999);
    expect(store.isRunning('sync.transfer')).toBe(true);
    await vi.advanceTimersByTimeAsync(1);
    expect(store.isRunning('sync.transfer')).toBe(false);
    notify({ event: 'tasks-changed', id: 1, payload: 3 });
    await vi.advanceTimersByTimeAsync(0);
    stop();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(invoke).toHaveBeenCalledTimes(4);
  } finally {
    vi.useRealTimers();
  }
});
