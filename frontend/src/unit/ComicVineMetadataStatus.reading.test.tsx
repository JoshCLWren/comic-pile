import { fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import ComicVineMetadataStatus from '../components/ComicVineMetadataStatus'
import type { ComicVineMetadataHydrationState } from '../hooks/useComicVineMetadataHydration'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'

const baseState = (retry: () => Promise<void>): ComicVineMetadataHydrationState => ({
  presentation: 'not_hydrated',
  message: 'Creator credits not yet hydrated',
  isHydrating: false,
  canRetry: true,
  retryAfterSeconds: null,
  retryLocked: false,
  retry,
})

const admin = cast<AuthContextValue>({
  user: { username: 'admin', is_admin: true },
})

it('shows one quiet empty line and no retry control to a reader', () => {
  render(<ComicVineMetadataStatus reading state={baseState(vi.fn())} />)
  expect(screen.getByTestId('creator-status-not_hydrated')).toHaveTextContent(
    "Creator details aren't available yet.",
  )
  expect(screen.queryByRole('button')).not.toBeInTheDocument()
  expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'false')
})

it('keeps an in-flight explicit refresh silent in the reader', () => {
  const retry = vi.fn(() => Promise.resolve())
  const { rerender } = render(
    <ComicVineMetadataStatus reading state={{ ...baseState(retry), isHydrating: true }} />,
  )
  expect(screen.getByRole('group', { name: 'Loading creator details' })).toBeInTheDocument()
  expect(screen.getByRole('status').textContent).toBe('')
  expect(screen.queryByRole('button')).not.toBeInTheDocument()

  rerender(
    <ComicVineMetadataStatus reading state={{ ...baseState(retry), presentation: 'failed' }} />,
  )
  expect(screen.getByText("Creator details aren't available right now.")).toBeInTheDocument()
  // A non-admin reader gets no retry loop on the reading screen.
  expect(screen.queryByRole('button')).not.toBeInTheDocument()
})

it('offers the explicit provider refresh to an admin reader', () => {
  const retry = vi.fn(() => Promise.resolve())
  render(
    <AuthContext.Provider value={admin}>
      <ComicVineMetadataStatus reading state={baseState(retry)} />
    </AuthContext.Provider>,
  )
  fireEvent.click(screen.getByRole('button', { name: 'Refresh from ComicVine' }))
  expect(retry).toHaveBeenCalledTimes(1)
})
