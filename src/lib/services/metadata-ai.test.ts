import { invoke } from '@tauri-apps/api/core';
import { expect, it, vi } from 'vitest';
import { metadataAi } from './metadata-ai';

it('serializes model writes and reads settings after pending writes even when one fails', async () => {
  const ipc = vi.mocked(invoke).mockReset();
  const { promise, reject } = Promise.withResolvers<void>();
  const first = { model: 'one/text', provider: '', reasoning: 'default' };
  const last = { model: 'two/text', provider: 'host', reasoning: 'low' };
  const saved = { configuration: { ...last, autoExtract: true } };
  ipc.mockReturnValueOnce(promise).mockResolvedValueOnce(undefined).mockResolvedValueOnce(saved);

  const failed = expect(metadataAi.setModel(first)).rejects.toThrow('route unavailable');
  const success = metadataAi.setModel(last);
  const settings = metadataAi.settings();
  await Promise.resolve();
  expect(ipc.mock.calls).toEqual([['metadata_set_model', first]]);
  reject(new Error('route unavailable'));
  await failed;
  await success;
  expect(await settings).toEqual(saved);
  expect(ipc.mock.calls).toEqual([
    ['metadata_set_model', first],
    ['metadata_set_model', last],
    ['metadata_settings'],
  ]);
});
