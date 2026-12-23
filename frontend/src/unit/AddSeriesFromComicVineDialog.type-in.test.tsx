import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import AddSeriesFromComicVineDialog from '../components/AddSeriesFromComicVineDialog'
import { ToastProvider } from '../contexts/ToastProvider'

/**
 * #7837: the Queue has one add entry point (ComicVine search). The typed form
 * is offered from inside it and must keep the text already typed.
 */
describe('AddSeriesFromComicVineDialog typed fallback', () => {
  it('offers the typed form with the current search text', () => {
    const onTypeIn = vi.fn()
    render(
      <ToastProvider>
        <AddSeriesFromComicVineDialog
          isOpen
          onClose={vi.fn()}
          onAdded={vi.fn()}
          onTypeIn={onTypeIn}
        />
      </ToastProvider>,
    )

    fireEvent.change(
      screen.getByPlaceholderText('Search series title (e.g., Batman, Saga, One Piece)'),
      { target: { value: 'Stormwatch' } },
    )
    fireEvent.click(screen.getByRole('button', { name: "Can't find it? Type it in" }))

    expect(onTypeIn).toHaveBeenCalledExactlyOnceWith('Stormwatch')
  })

  it('does not offer the typed form when the host has no such flow', () => {
    render(
      <ToastProvider>
        <AddSeriesFromComicVineDialog isOpen onClose={vi.fn()} onAdded={vi.fn()} />
      </ToastProvider>,
    )

    expect(screen.queryByRole('button', { name: /type it in/i })).not.toBeInTheDocument()
  })
})
