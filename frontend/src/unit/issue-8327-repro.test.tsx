import { fireEvent, render, screen, within } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { useState } from 'react'
import OverflowMenu from '../components/OverflowMenu'

/**
 * Reproduction probe for issue #8327: "After eating a comic the popup menu
 * has to be dismissed twice."
 *
 * Simulates opening the OverflowMenu, choosing an item that opens a dialog
 * (e.g. "Stop reading this series"), closing the dialog, and checking whether
 * the menu needs to be dismissed a second time.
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

describe('issue #8327: menu + dialog dismissal', () => {
  it('closes the menu when an item that opens a dialog is clicked', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    const menu = screen.getByRole('menu')

    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Stop reading this series' }))

    // Menu should be closed immediately after choosing the item.
    expect(screen.queryByRole('menu')).toBeNull()
    // Dialog should be open.
    expect(screen.getByTestId('dialog')).toBeInTheDocument()
  })

  it('dismisses the dialog without reopening the menu', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    fireEvent.click(within(screen.getByRole('menu')).getByRole('menuitem', { name: 'Stop reading this series' }))

    expect(screen.queryByRole('menu')).toBeNull()
    expect(screen.getByTestId('dialog')).toBeInTheDocument()

    fireEvent.click(screen.getByTestId('cancel'))

    expect(screen.queryByTestId('dialog')).toBeNull()
    // The menu must not reopen after the dialog is dismissed.
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('closes the menu in a single mousedown outside', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    // Click on an outside element (not the menu, not the trigger).
    const outside = document.createElement('div')
    document.body.appendChild(outside)
    fireEvent.mouseDown(outside)
    fireEvent.click(outside)

    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('does NOT close the menu on a click outside without mousedown (current gap)', () => {
    render(<MenuWithDialog />)

    const trigger = screen.getByTestId('roll-manage-menu')
    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    // A real tap produces mousedown then click, but if mousedown is missed,
    // the current code (mousedown-only) would not close on click alone.
    const outside = document.createElement('div')
    document.body.appendChild(outside)
    fireEvent.click(outside)

    expect(screen.queryByRole('menu')).toBeInTheDocument()
  })
})
