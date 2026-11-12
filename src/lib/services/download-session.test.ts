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
