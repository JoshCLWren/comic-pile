import { fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import ComicVineMetadataStatus from '../components/ComicVineMetadataStatus'
import type { ComicVineMetadataHydrationState } from '../hooks/useComicVineMetadataHydration'

it('keeps a real loading request and a manual retry silent in the reader', () => {
  const retry = vi.fn(() => Promise.resolve())
  const state: ComicVineMetadataHydrationState = {
    presentation: 'not_hydrated', message: 'Creator credits not yet hydrated',
    isHydrating: true, canRetry: true, retryAfterSeconds: null, retryLocked: false, retry,
  }
  const panel = (overrides: Partial<ComicVineMetadataHydrationState>) =>
    <ComicVineMetadataStatus reading state={{ ...state, ...overrides }} />
  const { rerender } = render(panel({}))
  const expectQuietLoading = () => {
    expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'true')
    expect(screen.getByRole('group', { name: 'Loading creator details' })).toBeInTheDocument()
    expect(screen.getByRole('status').textContent).toBe('')
    expect(screen.queryByText(/hydrat|retrying/i)).not.toBeInTheDocument()
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
  }
  expectQuietLoading()
  const failed = { presentation: 'failed', isHydrating: false } as const
  rerender(panel(failed))
  expect(screen.getByText("Creator details aren't available right now.")).toBeInTheDocument()
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
  expect(retry).toHaveBeenCalledTimes(1)
  rerender(panel({ ...failed, isHydrating: true }))
  expectQuietLoading()
  rerender(panel({ ...failed, retryLocked: true }))
  expect(screen.getByRole('button', { name: 'Try again' })).toBeDisabled()
})
