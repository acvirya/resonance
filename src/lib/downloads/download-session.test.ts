import { expect, it } from 'vitest';
import { recoverJobs } from './download-session';
const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube',
  title: 'Song',
  duration: 1,
  filePath: 'C:/private/audio',
  coverUrl: 'http://127.0.0.1/token',
};
it('recovers active jobs without signed URLs, paths, stale percentages or duplicate sources', () => {
  const jobs = recoverJobs([
    { jobId: 'one', track, stage: 'downloading', percent: 60 },
    { jobId: 'two', track, stage: 'queued' },
    { jobId: 'three', track, stage: 'completed' },
    { jobId: 'four', track: { ...track, youtubeId: '../escape' }, stage: 'queued' },
    null,
  ]);
  expect(jobs.map((job) => job.stage)).toEqual(['interrupted', 'completed']);
  expect(jobs[0].percent).toBeNull();
  expect(jobs[0].track).not.toHaveProperty('filePath');
  expect(jobs[0].track).not.toHaveProperty('coverUrl');
  expect(recoverJobs([{ jobId: 'cancel', track, stage: 'cancelling' }])[0].stage).toBe('cancelled');
});
it('keeps both cancellation history and a resumable job for the same source in either order', () => {
  const cancelled = { jobId: 'old', track, stage: 'cancelling' };
  const retry = { jobId: 'retry', track, stage: 'queued' };
  for (const entries of [
    [cancelled, retry],
    [retry, cancelled],
  ]) {
    expect(Object.fromEntries(recoverJobs(entries).map((job) => [job.jobId, job.stage]))).toEqual({
      old: 'cancelled',
      retry: 'interrupted',
    });
  }
});
it('retains recent grouped cancellation for Undo but discards expired or malformed references', () => {
  const id = '12345678-1234-1234-1234-123456789abc';
  const jobs = recoverJobs([
    { jobId: 'recent', track, stage: 'cancelled', cancelledByChange: { id, at: Date.now() } },
    { jobId: 'old', track, stage: 'cancelled', cancelledByChange: { id, at: 0 } },
    {
      jobId: 'bad',
      track,
      stage: 'cancelled',
      cancelledByChange: { id: 'invalid', at: Date.now() },
    },
  ]);
  expect(jobs[0].cancelledByChange?.id).toBe(id);
  expect(jobs[1]).not.toHaveProperty('cancelledByChange');
  expect(jobs[2]).not.toHaveProperty('cancelledByChange');
});
it('preserves automatic job identity and membership when recovering interrupted transfers', () => {
  const [job] = recoverJobs([
    {
      jobId: 'auto',
      track: { ...track, inLibrary: true, isFavorite: true },
      automatic: true,
      stage: 'queued',
    },
  ]);
  expect(job).toMatchObject({
    jobId: 'auto',
    automatic: true,
    stage: 'interrupted',
    track: { inLibrary: true, isFavorite: true },
  });
  expect(job.track.filePath).toBeUndefined();
});

it('preserves the remaining HTTP 403 cooldown and retry budget on recovery', () => {
  const forbiddenUntil = Date.now() + 30_000;
  const [job] = recoverJobs([
    { jobId: 'retry', track, stage: 'cooldown', forbiddenRetries: 2, forbiddenUntil },
  ]);
  expect(job).toMatchObject({ stage: 'interrupted', forbiddenRetries: 2, forbiddenUntil });
});
