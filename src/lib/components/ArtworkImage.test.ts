import { createRawSnippet } from 'svelte';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import ArtworkImage from './ArtworkImage.svelte';

const youtubeId = 'abcdefghijk';
const thumbnail = `https://i.ytimg.com/vi/${youtubeId}/hqdefault.jpg`;
const musicCover = 'https://yt3.googleusercontent.com/music-cover=w544-h544-l90-rj';
const children = createRawSnippet(() => ({ render: () => '<span>Missing artwork</span>' }));

it('tries the local sidecar, Music artwork and the same video thumbnail once before a placeholder', async () => {
  render(ArtworkImage, {
    sources: [null, ' ', 'data:image/png;base64,sidecar', musicCover, musicCover],
    youtubeId,
    alt: 'Song cover',
    children,
  });
  let image = screen.getByRole('img');
  expect(image).toHaveAttribute('src', 'data:image/png;base64,sidecar');
  expect(image).toHaveAttribute('referrerpolicy', 'no-referrer');
  expect(image).toHaveAttribute('loading', 'lazy');
  await fireEvent.error(image);
  image = screen.getByRole('img');
  expect(image).toHaveAttribute('src', musicCover);
  await fireEvent.error(image);
  image = screen.getByRole('img');
  expect(image).toHaveAttribute('src', thumbnail);
  await fireEvent.error(image);
  expect(screen.queryByRole('img')).toBeNull();
  expect(screen.getByText('Missing artwork')).toBeVisible();
});

it('does not retry failed sources on metadata-only updates, but accepts a refreshed cover', async () => {
  const { rerender } = render(ArtworkImage, {
    sources: [musicCover],
    youtubeId,
    alt: 'Old title',
    children,
  });
  await fireEvent.error(screen.getByRole('img'));
  await rerender({ sources: [musicCover], youtubeId, alt: 'Edited title', children });
  expect(screen.getByRole('img', { name: 'Edited title' })).toHaveAttribute('src', thumbnail);
  await fireEvent.error(screen.getByRole('img'));
  await rerender({ sources: [musicCover], youtubeId, alt: 'Edited again', children });
  expect(screen.queryByRole('img')).toBeNull();
  const refreshed = 'https://yt3.googleusercontent.com/refreshed-cover';
  await rerender({ sources: [refreshed], youtubeId, alt: 'Refreshed', children });
  expect(screen.getByRole('img')).toHaveAttribute('src', refreshed);
});

it('resets failures for a new track and ignores an old image error after track replacement', async () => {
  const { rerender } = render(ArtworkImage, {
    sources: [musicCover],
    youtubeId,
    alt: 'First song',
    children,
  });
  await fireEvent.error(screen.getByRole('img'));
  const previous = screen.getByRole('img');
  await rerender({
    sources: [musicCover],
    youtubeId: '12345678901',
    alt: 'Second song',
    loading: 'eager',
    children,
  });
  await fireEvent.error(previous);
  expect(screen.getByRole('img', { name: 'Second song' })).toHaveAttribute('src', musicCover);
  expect(screen.getByRole('img')).toHaveAttribute('loading', 'eager');
});

it('does not request a fallback for an absent cover or an invalid video identity', async () => {
  const { rerender } = render(ArtworkImage, {
    sources: [undefined, null, ' '],
    youtubeId,
    alt: 'No artwork',
    children,
  });
  expect(screen.queryByRole('img')).toBeNull();
  await rerender({ sources: [musicCover], youtubeId: '../not-an-id', alt: 'Invalid', children });
  await fireEvent.error(screen.getByRole('img'));
  expect(screen.queryByRole('img')).toBeNull();
});

it('does not retry a thumbnail that is already the primary cover', async () => {
  render(ArtworkImage, { sources: [thumbnail], youtubeId, alt: 'Video artwork', children });
  await fireEvent.error(screen.getByRole('img'));
  expect(screen.queryByRole('img')).toBeNull();
});
