import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import SearchField from './SearchField.svelte';

it('clears the query without submitting and returns keyboard focus to the search input', async () => {
  render(SearchField, { value: 'artist', label: 'Find music' });
  const input = screen.getByRole('searchbox', { name: 'Find music' });
  const clear = screen.getByRole('button', { name: 'Clear search' });
  expect(clear).toHaveAttribute('type', 'button');
  await fireEvent.click(clear);
  expect(input).toHaveValue('');
  expect(input).toHaveFocus();
  expect(screen.queryByRole('button')).not.toBeInTheDocument();
});
