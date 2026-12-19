import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { CblAdoptionConfirmModal } from '../components/CblAdoptionConfirmModal'

describe('CblAdoptionConfirmModal plain-language copy', () => {
  it('uses Add to my reading lists copy, writes only on confirm, and hides numeric IDs', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    const onConfirm = vi.fn()
    render(
      <CblAdoptionConfirmModal
        isOpen
        listId={null}
        listName={null}
        sourceTitle="Ultimate Universe"
        consequenceLine={null}
        beforeLine="No Reading List has been created for this source yet."
        afterLine="3 issues in the owned Reading List"
        onClose={onClose}
        onConfirm={onConfirm}
      />,
    )

    expect(
      screen.getByRole('heading', { name: 'Add to my reading lists?' }),
    ).toBeInTheDocument()
    const dialog = screen.getByRole('dialog')
    expect(dialog).not.toHaveTextContent('Reading List #')
    expect(dialog).not.toHaveTextContent(/\b\d{3,}\b/)

    const confirm = screen.getByRole('button', { name: 'Add to my reading lists' })
    await user.click(confirm)
    expect(onConfirm).toHaveBeenCalledTimes(1)
    expect(onClose).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('names the list being updated instead of exposing its numeric ID', async () => {
    const user = userEvent.setup()
    const onConfirm = vi.fn()
    render(
      <CblAdoptionConfirmModal
        isOpen
        listId={4815}
        listName="Saga Deluxe"
        sourceTitle="Saga"
        consequenceLine={null}
        beforeLine="Saga Deluxe · 12 issues"
        afterLine={null}
        onClose={vi.fn()}
        onConfirm={onConfirm}
      />,
    )

    expect(
      screen.getByRole('heading', { name: 'Update this Reading List?' }),
    ).toBeInTheDocument()
    expect(
      screen.getByText(/^Update “Saga Deluxe” with Saga\?/),
    ).toBeInTheDocument()
    const dialog = screen.getByRole('dialog')
    expect(dialog).not.toHaveTextContent('4815')
    expect(dialog).not.toHaveTextContent('Reading List #')

    await user.click(screen.getByRole('button', { name: 'Update Reading List' }))
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })

  it('uses a plain fallback when the updated Reading List has no name', () => {
    render(
      <CblAdoptionConfirmModal
        isOpen
        listId={4815}
        listName={null}
        sourceTitle="Saga"
        consequenceLine={null}
        beforeLine="Your Reading List · 1 issue"
        afterLine={null}
        onClose={vi.fn()}
        onConfirm={vi.fn()}
      />,
    )

    expect(
      screen.getByText(/^Update your Reading List with Saga\?/),
    ).toBeInTheDocument()
    const dialog = screen.getByRole('dialog')
    expect(dialog).not.toHaveTextContent('4815')
    expect(dialog).not.toHaveTextContent('Reading List #')
  })
})
