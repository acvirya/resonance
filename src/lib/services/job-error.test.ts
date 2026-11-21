import { describe, expect, it } from 'vitest';
import { jobErrorMessage } from './job-error';

describe('jobErrorMessage', () => {
  it.each([
    ['Unduhan melewati batas waktu', 'The download timed out'],
    [
      'Batas permintaan OpenRouter tercapai · batas percobaan tercapai',
      'The OpenRouter rate limit was reached · retry limit reached',
    ],
    [
      'Deskripsi YouTube tidak dapat diambil: HTTP 503',
      'Could not retrieve the YouTube description: HTTP 503',
    ],
    ['OpenRouter menolak permintaan (HTTP 422)', 'OpenRouter rejected the request (HTTP 422)'],
    ['Could not connect to OpenRouter', 'Could not connect to OpenRouter'],
    ['Provider error for 夏色カメラロール', 'Provider error for 夏色カメラロール'],
  ])('displays %s as %s', (message, expected) => {
    expect(jobErrorMessage(message)).toBe(expected);
  });
});
