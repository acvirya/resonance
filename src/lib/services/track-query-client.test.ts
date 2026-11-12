import { expect, it, vi } from 'vitest';
import { TrackQueryClient, type QueryWorker } from './track-query-client';
import type { QueryRequest } from './track-query';
import type { Track } from '$lib/types/music';

const song: Track = {
  id: 'one',
  title: 'One',
  source: 'local',
  duration: 1,
  coverUrl: 'large-cover',
};
function fixture() {
  const messages: QueryRequest[] = [];
  const worker: QueryWorker = {
    onmessage: null,
    onerror: null,
    postMessage: (message) => {
      messages.push(message);
    },
    terminate: vi.fn(),
  };
  const result = vi.fn(),
    error = vi.fn();
  const client = new TrackQueryClient(worker, result, error);
  const reply = (id: number) =>
    worker.onmessage?.({ data: { id, indices: Uint32Array.of(0) } } as MessageEvent);
  return { client, worker, messages, result, error, reply };
}

it('sends lightweight metadata once and rejects stale replies after typing or replacing data', () => {
  const { client, messages, result, reply } = fixture();
  const tracks = [song];
  client.query(tracks, '', 'title', 'asc');
  client.query(tracks, 'o', 'title', 'asc');
  expect(messages[0].tracks?.[0]).not.toHaveProperty('coverUrl');
  expect(messages[1].tracks).toBeUndefined();
  reply(1);
  expect(result).not.toHaveBeenCalled();
  const changed = [{ ...song, title: 'Edited' }];
  client.query(changed, '', 'title', 'asc');
  reply(2);
  expect(result).not.toHaveBeenCalled();
  reply(3);
  expect(result).toHaveBeenCalledExactlyOnceWith(changed);
});

it('reports worker failures and releases its thread and callbacks on disposal', () => {
  const { client, worker, messages, result, error, reply } = fixture();
  client.query([song], '', 'title', 'asc');
  worker.onerror?.({} as ErrorEvent);
  expect(error).toHaveBeenCalledOnce();
  client.dispose();
  client.query([song], '', 'title', 'asc');
  reply(1);
  expect(messages).toHaveLength(1);
  expect(result).not.toHaveBeenCalled();
  expect(worker.terminate).toHaveBeenCalledOnce();
  expect(worker.onerror).toBeNull();
});
