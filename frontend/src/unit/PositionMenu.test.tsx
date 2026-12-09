import { act, fireEvent, render as baseRender, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import PositionMenu from '../components/PositionMenu'
import { SNOOZE_REQUIRES_PENDING_SERIES_REASON } from '../components/snoozeAvailability'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'

function render(ui: React.ReactElement) {
  return baseRender(<PositionMenuProvider>{ui}</PositionMenuProvider>)
}

const mockThread = {
  id: 1,
  title: 'Saga',
  status: 'active' as const,
  queue_position: 1,
  issues_remaining: 5,
  notes: null,
  total_issues: null,
  next_unread_issue_id: null,
  next_unread_issue_number: null,
  reading_progress: null,
  blocking_reasons: [],
  is_blocked: false,
  last_activity_at: null,
  created_at: '2024-01-01T00:00:00Z',
}

describe('PositionMenu', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    Object.defineProperty(document.documentElement, 'clientWidth', {
      configurable: true,
      value: 1024,
    })
  })

  it('renders the overflow menu trigger button', () => {
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )
    expect(screen.getByRole('button', { name: /series actions/i })).toBeInTheDocument()
  })

  it('opens the dropdown menu when the trigger button is clicked', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)

    expect(screen.getByRole('menu')).toBeInTheDocument()
    expect(screen.getAllByRole('menuitem')).toHaveLength(6)
  })

  it('renders every action with the shared icon vocabulary instead of emoji', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        onRemoveFromQueue={vi.fn()}
        snoozeLabel="Snooze"
        onSnooze={vi.fn()}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    for (const item of screen.getAllByRole('menuitem')) {
      expect(item.querySelector('svg')).not.toBeNull()
      expect(item.textContent ?? '').not.toMatch(
        /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u,
      )
    }
  })

  it('renders the open menu in the document overlay layer', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    const overlayRoot = document.querySelector('[data-overlay-root="true"]')
    expect(overlayRoot).not.toBeNull()
    expect(screen.getByRole('menu').parentElement).toBe(overlayRoot)
    expect(overlayRoot?.parentElement).toBe(document.body)
  })

  it('repositions the portaled menu when the viewport changes', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    // SAFETY: the stub returns the partial shape the component reads
    vi.spyOn(trigger, 'getBoundingClientRect').mockReturnValue({
      bottom: 100,
      right: 200,
    } as DOMRect)
    await user.click(trigger)

    const menu = screen.getByRole('menu')
    expect(menu).toHaveStyle({ top: '104px' })
    expect(menu).toHaveStyle({ right: '812px' })

    // SAFETY: the stub returns the partial shape the component reads
    vi.spyOn(trigger, 'getBoundingClientRect').mockReturnValue({
      bottom: 160,
      right: 300,
    } as DOMRect)
    await act(async () => {
      window.dispatchEvent(new Event('resize'))
    })

    expect(menu).toHaveStyle({ top: '164px' })
    expect(menu).toHaveStyle({ right: '724px' })
  })

  it('clamps the menu to the right edge and flips it above a low trigger', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )
    const trigger = screen.getByRole('button', { name: /series actions/i })
    // SAFETY: the stub returns the partial shape the component reads
    vi.spyOn(trigger, 'getBoundingClientRect').mockReturnValue({
      top: 700,
      bottom: 740,
      right: 1020,
    } as DOMRect)
    await user.click(trigger)

    const menu = screen.getByRole('menu')
    expect(menu).toHaveStyle({ top: '396px', right: '4px' })
  })

  it('shows Move to Front, Reposition, and Move to Back options', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)

    expect(screen.getByText('Move to Front')).toBeInTheDocument()
    expect(screen.getByText('Reposition\u2026')).toBeInTheDocument()
    expect(screen.getByText('Move to Back')).toBeInTheDocument()
  })

  it('shows the three position actions when position order is active', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        positionActionsAvailable
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    expect(screen.getByRole('menuitem', { name: 'Move to front' })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: 'Reposition series' })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: 'Move to back' })).toBeInTheDocument()
  })

  it('hides the three position actions when position order is not active (#3771)', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        positionActionsAvailable={false}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    expect(screen.queryByRole('menuitem', { name: 'Move to front' })).not.toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'Reposition series' })).not.toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'Move to back' })).not.toBeInTheDocument()
    expect(screen.queryByText('Move to Front')).not.toBeInTheDocument()
    expect(screen.queryByText('Reposition\u2026')).not.toBeInTheDocument()
    expect(screen.queryByText('Move to Back')).not.toBeInTheDocument()
  })

  it('keeps unrelated actions such as Remove from Queue when position actions are hidden', async () => {
    const user = userEvent.setup()
    const onRemoveFromQueue = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        onRemoveFromQueue={onRemoveFromQueue}
        positionActionsAvailable={false}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    const removeItem = screen.getByRole('menuitem', { name: 'Remove from queue' })
    expect(removeItem).toBeInTheDocument()
    await user.click(removeItem)
    expect(onRemoveFromQueue).toHaveBeenCalledWith(1)
  })

  it('calls onMoveToFront when Move to Front is clicked', async () => {
    const user = userEvent.setup()
    const onMoveToFront = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={onMoveToFront}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    await user.click(screen.getByText('Move to Front'))

    expect(onMoveToFront).toHaveBeenCalledWith(1)
  })

  it('calls onMoveToBack when Move to Back is clicked', async () => {
    const user = userEvent.setup()
    const onMoveToBack = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={onMoveToBack}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    await user.click(screen.getByText('Move to Back'))

    expect(onMoveToBack).toHaveBeenCalledWith(1)
  })

  it('calls onReposition when Reposition is clicked', async () => {
    const user = userEvent.setup()
    const onReposition = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={onReposition}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    await user.click(screen.getByText('Reposition\u2026'))

    expect(onReposition).toHaveBeenCalledWith(mockThread)
  })

  it('calls onEdit when Edit Series is clicked', async () => {
    const user = userEvent.setup()
    const onEdit = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={onEdit}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    await user.click(screen.getByText('Edit Series'))

    expect(onEdit).toHaveBeenCalledWith(mockThread)
  })

  it('calls onDependencies when Dependencies is clicked', async () => {
    const user = userEvent.setup()
    const onDependencies = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={onDependencies}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    await user.click(screen.getByText('Dependencies'))

    expect(onDependencies).toHaveBeenCalledWith(mockThread)
  })

  it('calls onDelete when Delete Series is clicked', async () => {
    const user = userEvent.setup()
    const onDelete = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={onDelete}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    await user.click(screen.getByText('Delete Series'))

    expect(onDelete).toHaveBeenCalledWith(1)
  })

  it('closes the menu after clicking a menu item', async () => {
    const user = userEvent.setup()
    const onMoveToFront = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={onMoveToFront}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    await user.click(screen.getByText('Move to Front'))
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
  })

  it('closes the menu on Escape key press', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
  })

  it('closes the menu on outside click', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()

    await user.click(document.body)
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
  })

  it('has correct ARIA attributes on the trigger button', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    expect(trigger).toHaveAttribute('aria-haspopup', 'menu')

    await user.click(trigger)
    expect(trigger).toHaveAttribute('aria-expanded', 'true')
  })

  it('opens the menu when Enter is pressed on the trigger', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{Enter}')

    expect(screen.getByRole('menu')).toBeInTheDocument()
  })

  it('opens the menu when Space is pressed on the trigger', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard(' ')

    expect(screen.getByRole('menu')).toBeInTheDocument()
  })

  it('does not toggle twice when the keyboard activation also emits a click', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )
    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{Enter}')
    // Dispatch the keyboard-generated click synchronously so the component's
    // Enter/Space dedup guard is always active when it arrives, mirroring how a
    // browser emits the click in the same activation as the key. An await here
    // lets real time race the guard's reset window and flakes CI.
    fireEvent.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()
  })

  it('navigates menu items with arrow keys', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{Enter}')

    const menuItems = screen.getAllByRole('menuitem')
    expect(document.activeElement).toBe(menuItems[0])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[1])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[2])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[3])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[4])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[5])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[0])
  })

  it('explains why the snooze entry is disabled instead of silently doing nothing (#3260)', async () => {
    const user = userEvent.setup()
    const onSnooze = vi.fn()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        snoozeLabel="Snooze"
        snoozeDisabled
        onSnooze={onSnooze}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    const snoozeItem = screen.getByRole('menuitem', { name: 'Snooze' })
    expect(snoozeItem).toBeDisabled()
    expect(snoozeItem).toHaveAttribute('title', SNOOZE_REQUIRES_PENDING_SERIES_REASON)
    expect(onSnooze).not.toHaveBeenCalled()
  })

  it('omits the disabled explanation from an available snooze entry', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        snoozeLabel="Snooze"
        snoozeDisabled={false}
        onSnooze={vi.fn()}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    const snoozeItem = screen.getByRole('menuitem', { name: 'Snooze' })
    expect(snoozeItem).toBeEnabled()
    expect(snoozeItem).not.toHaveAttribute('title')
  })

  it('honors an explicit disabled reason for the snooze entry', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        snoozeLabel="Unsnooze"
        snoozeDisabled
        snoozeDisabledReason="Backoff has not elapsed"
        onSnooze={vi.fn()}
      />
    )

    await user.click(screen.getByRole('button', { name: /series actions/i }))

    expect(screen.getByRole('menuitem', { name: 'Unsnooze' })).toHaveAttribute(
      'title',
      'Backoff has not elapsed',
    )
  })

  it('moves focus upward through portaled menu items and back to its trigger', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    await user.click(trigger)
    const menuItems = screen.getAllByRole('menuitem')
    menuItems[1].focus()

    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(menuItems[0])
    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(trigger)
  })

  it('only one overflow menu can be open at a time', async () => {
    const user = userEvent.setup()
    const mockThread1 = {
      ...mockThread,
      id: 1,
      title: 'Thread 1',
    }
    const mockThread2 = {
      ...mockThread,
      id: 2,
      title: 'Thread 2',
    }

    render(
      <>
        <PositionMenu
          thread={mockThread1}
          onMoveToFront={vi.fn()}
          onReposition={vi.fn()}
          onMoveToBack={vi.fn()}
          onEdit={vi.fn()}
          onDependencies={vi.fn()}
          onDelete={vi.fn()}
        />
        <PositionMenu
          thread={mockThread2}
          onMoveToFront={vi.fn()}
          onReposition={vi.fn()}
          onMoveToBack={vi.fn()}
          onEdit={vi.fn()}
          onDependencies={vi.fn()}
          onDelete={vi.fn()}
        />
      </>
    )

    const triggers = screen.getAllByRole('button', { name: /series actions/i })

    await user.click(triggers[0])
    expect(screen.getAllByRole('menu')).toHaveLength(1)
    expect(triggers[0]).toHaveAttribute('aria-expanded', 'true')
    expect(triggers[1]).toHaveAttribute('aria-expanded', 'false')

    await user.click(triggers[1])
    expect(screen.getAllByRole('menu')).toHaveLength(1)
    expect(triggers[0]).toHaveAttribute('aria-expanded', 'false')
    expect(triggers[1]).toHaveAttribute('aria-expanded', 'true')

    await user.click(triggers[0])
    expect(screen.getAllByRole('menu')).toHaveLength(1)
    expect(triggers[0]).toHaveAttribute('aria-expanded', 'true')
    expect(triggers[1]).toHaveAttribute('aria-expanded', 'false')
  })

  it('navigates menu items with arrow keys when explanation note is present (alphabetical sort)', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        positionActionsAvailable
        sortBy="alphabetical"
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{Enter}')

    // The explanation note should be visible
    expect(screen.getByText('These actions change the saved position order')).toBeInTheDocument()

    // First menu item should be focused (skipping the explanation note)
    const menuItems = screen.getAllByRole('menuitem')
    expect(document.activeElement).toBe(menuItems[0])

    // Navigate down through all items
    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[1])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[2])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[3])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[4])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[5])

    // Should wrap to the first item
    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[0])
  })

  it('navigates menu items with arrow keys when explanation note is present (created sort)', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        positionActionsAvailable
        sortBy="created"
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{Enter}')

    // The explanation note should be visible
    expect(screen.getByText('These actions change the saved position order')).toBeInTheDocument()

    // First menu item should be focused (skipping the explanation note)
    const menuItems = screen.getAllByRole('menuitem')
    expect(document.activeElement).toBe(menuItems[0])

    // Navigate up from first item should go to trigger
    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(trigger)
  })

  it('focuses first button item when opening menu from keyboard with explanation note present', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        positionActionsAvailable
        sortBy="alphabetical"
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{ArrowDown}') // Open menu

    // The explanation note should be visible
    expect(screen.getByText('These actions change the saved position order')).toBeInTheDocument()

    // First menu item should be focused (skipping the explanation note)
    const menuItems = screen.getAllByRole('menuitem')
    expect(document.activeElement).toBe(menuItems[0])
  })

  it('re-enters an already-open menu from the trigger with ArrowDown and Enter', async () => {
    const user = userEvent.setup()
    render(
      <PositionMenu
        thread={mockThread}
        onMoveToFront={vi.fn()}
        onReposition={vi.fn()}
        onMoveToBack={vi.fn()}
        onEdit={vi.fn()}
        onDependencies={vi.fn()}
        onDelete={vi.fn()}
        positionActionsAvailable
        sortBy="alphabetical"
      />
    )

    const trigger = screen.getByRole('button', { name: /series actions/i })
    trigger.focus()
    await user.keyboard('{ArrowDown}')
    const menuItems = screen.getAllByRole('menuitem')
    expect(document.activeElement).toBe(menuItems[0])

    // ArrowUp from the first action returns focus to the trigger while the
    // menu stays open. ArrowDown must re-enter the menu even though `isOpen`
    // never changes, so the open-transition focus effect cannot run (#4290).
    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(trigger)
    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(menuItems[0])

    // Enter from the trigger must enter the open menu the same way.
    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(trigger)
    await user.keyboard('{Enter}')
    expect(document.activeElement).toBe(menuItems[0])
  })
})
