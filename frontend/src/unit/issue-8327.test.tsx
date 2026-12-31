import { fireEvent, render, screen, within } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { useState } from 'react'
import OverflowMenu from '../components/OverflowMenu'

/**
 * Regression coverage for issue #8327: "After eating a comic the popup menu
 * has to be dismissed twice."
 *
 * These tests verify that the OverflowMenu collapses in a single interaction:
 * choosing an item, clicking outside, or toggling the trigger each dismiss the
 * menu once, and dismissing a dialog opened from a menu item does not re-open
 * the menu (which would force the reader to dismiss it a second time).
 */
function MenuWithDialog() {
  const [dialogOpen, setDialogOpen] = useState(false)
  const items = [
    {
      key: 'stop-reading',
      label: 'Stop reading this series',
      onSelect: () => setDialogOpen(true),
    },
    { key: 'b', label: 'Second', onSelect: vi.fn() },
  ]
  return (
    <div>
      <OverflowMenu label="Manage" items={items} triggerTestId="roll-manage-menu" />
      {dialogOpen && (
        <div data-testid="dialog">
          <button data-testid="cancel" onClick={() => setDialogOpen(false)}>
            Cancel
          </button>
        </div>
      )}
    </div>
  )
}

describe('issue #8327: OverflowMenu dismisses once, not twice', () => {
  it('dismisses the menu in a single click when choosing an item', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    const menu = screen.getByRole('menu')

    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Stop reading this series' }))

    expect(screen.queryByRole('menu')).toBeNull()
    expect(screen.getByTestId('dialog')).toBeInTheDocument()
  })

  it('dismisses the dialog without reopening the menu', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    fireEvent.click(
      within(screen.getByRole('menu')).getByRole('menuitem', { name: 'Stop reading this series' })
    )

    expect(screen.queryByRole('menu')).toBeNull()
    expect(screen.getByTestId('dialog')).toBeInTheDocument()

    fireEvent.click(screen.getByTestId('cancel'))

    expect(screen.queryByTestId('dialog')).toBeNull()
    // The menu must stay closed: dismissing the dialog must not require a
    // second dismissal of the menu.
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('dismisses the menu in a single click outside', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    const outside = document.createElement('div')
    document.body.appendChild(outside)
    fireEvent.mouseDown(outside)
    fireEvent.click(outside)

    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('toggles closed with a single click on the trigger', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    fireEvent.click(trigger)

    expect(screen.queryByRole('menu')).toBeNull()
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
  })

  it('keeps toggling open and closed across repeated interactions', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    fireEvent.click(trigger)
    expect(screen.queryByRole('menu')).toBeNull()

    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    const outside = document.createElement('div')
    document.body.appendChild(outside)
    fireEvent.click(outside)

    expect(screen.queryByRole('menu')).toBeNull()
  })
})
