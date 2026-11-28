import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { galleryCoverWidth } from '../pages/RollPage/coverBoardLayout'
import { MobileGallery } from '../pages/RollPage/components/MobileGallery'
import type { RollBootstrapThread } from '../types/rollBootstrap'

const pool: RollBootstrapThread[] = [
  { id: 1, title: 'Alpha', format: 'Comic', issue_number: '0' },
  { id: 2, title: 'Beta', format: 'Comic' },
  { id: 3, title: 'Gamma', format: 'Comic' },
]

function renderGallery(onThreadClick = vi.fn()) {
  render(
    <MobileGallery
      pool={pool}
      cardByIssueId={new Map()}
      isRolling={false}
      winningThreadId={null}
      dieSlot={null}
      onThreadClick={onThreadClick}
    />,
  )
  return { onThreadClick }
}

describe('Night Shift mobile gallery (#5981)', () => {
  it('bounds the cover by the available track height and keeps the width cap', () => {
    expect(galleryCoverWidth(390, 150)).toBe(96)
    expect(galleryCoverWidth(390, 400)).toBe(250)
    expect(galleryCoverWidth(320, 400)).toBe(208)
    expect(galleryCoverWidth(320, 480)).toBe(208)
    expect(galleryCoverWidth(667, 375)).toBe(250)
  })

  it('preserves the exact visible issue identity and updates it when browsing', async () => {
    const user = userEvent.setup()
    renderGallery()
    const title = screen.getByTestId('roll-gallery-title')
    expect(title).toHaveTextContent('Alpha #0')
    await user.click(screen.getByRole('button', { name: 'Next comic' }))
    expect(title).toHaveTextContent('Beta')
  })

  it('wraps in both directions and reports the browsing position', async () => {
    const user = userEvent.setup()
    renderGallery()
    expect(screen.getByText('1 / 3')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Next comic' }))
    expect(screen.getByText('2 / 3')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Next comic' }))
    expect(screen.getByText('3 / 3')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Next comic' }))
    expect(screen.getByText('1 / 3')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Previous comic' }))
    expect(screen.getByText('3 / 3')).toBeInTheDocument()
  })

  it('moves by keyboard without opening actions, then opens them on the active cover', async () => {
    const user = userEvent.setup()
    const { onThreadClick } = renderGallery()
    const gallery = screen.getByRole('group', { name: /use arrow keys to browse/i })

    gallery.focus()
    await user.keyboard('{ArrowRight}')
    expect(screen.getByText('2 / 3')).toBeInTheDocument()
    expect(onThreadClick).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: /Die face 2: Beta/i }))
    expect(onThreadClick).toHaveBeenCalledWith(pool[1])
  })

  it('brings a tapped neighbor to center before opening its actions', async () => {
    const user = userEvent.setup()
    const { onThreadClick } = renderGallery()

    await user.click(screen.getByRole('button', { name: /Die face 3: Gamma/i }))
    expect(screen.getByText('3 / 3')).toBeInTheDocument()
    expect(onThreadClick).not.toHaveBeenCalled()
  })
})
