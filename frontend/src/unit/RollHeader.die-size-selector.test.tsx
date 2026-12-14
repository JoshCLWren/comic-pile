/**
 * Issue #6937: one compact current-size selector replaces the desktop
 * seven-button die ladder (and its redundant standalone die label) plus the
 * phone dialog picker. The single trigger shows the authoritative die at
 * every width; choosing a size calls the existing set-die handler once and
 * never opens the Reset Dice dialog.
 */
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'

import { RollHeader } from '../pages/RollPage/components/RollHeader'

vi.mock('../components/Tooltip', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))

function headerProps(overrides: Partial<React.ComponentProps<typeof RollHeader>> = {}) {
  return {
    currentDie: 6,
    dieSize: 6,
    snoozedThreads: [],
    pool: [],
    isRatingView: false,
    setDiePending: false,
    onSetDie: vi.fn(),
    onOpenOverride: vi.fn(),
    onOpenDieModal: vi.fn(),
    ...overrides,
  }
}

function renderHeader(overrides: Partial<React.ComponentProps<typeof RollHeader>> = {}) {
  const props = headerProps(overrides)
  const utils = render(
    <MemoryRouter>
      <RollHeader {...props} />
    </MemoryRouter>,
  )
  return { ...utils, props }
}

async function openSizeMenu(user: ReturnType<typeof userEvent.setup>) {
  const trigger = screen.getByTestId('roll-die-size-trigger')
  await user.click(trigger)
  const menu = await screen.findByRole('menu', { name: /^current die d\d+$/i })
  return { trigger, menu }
}

describe('RollHeader compact die-size selector (#6937)', () => {
  it('renders exactly one current-size trigger instead of the ladder and label', () => {
    renderHeader()

    const triggers = screen.getAllByTestId('roll-die-size-trigger')
    expect(triggers).toHaveLength(1)
    expect(triggers[0]).toHaveAccessibleName('Current die d6')
    expect(triggers[0]).toHaveTextContent('d6')
    expect(triggers[0]).toHaveAttribute('aria-haspopup', 'menu')
    expect(triggers[0]).toHaveAttribute('aria-expanded', 'false')
    // No desktop `Die sizes` group, no redundant standalone die label, and
    // no size buttons until the menu opens.
    expect(screen.queryByRole('group', { name: 'Die sizes' })).toBeNull()
    expect(document.getElementById('header-die-label')).toBeNull()
    expect(screen.queryAllByRole('menuitemradio')).toHaveLength(0)
    // The 44px touch target is structural (min-h-11 / min-w-11).
    expect(triggers[0].className).toContain('min-h-11')
    expect(triggers[0].className).toContain('min-w-11')
  })

  it('retains die help as the trigger accessible description, not a visible label', () => {
    renderHeader()

    const trigger = screen.getByTestId('roll-die-size-trigger')
    const descriptionId = trigger.getAttribute('aria-describedby')
    expect(descriptionId).toBeTruthy()
    const description = document.getElementById(descriptionId!)
    expect(description).toHaveTextContent(
      'The die picks randomly from the series in play.',
    )
    expect(description).toHaveTextContent('d2→d4→d6→d8→d10→d12→d20')
    expect(description?.className).toContain('sr-only')
  })

  it('lists every authoritative ladder size with only the current die checked', async () => {
    const user = userEvent.setup()
    renderHeader({ currentDie: 8 })
    const { menu } = await openSizeMenu(user)

    const items = within(menu).getAllByRole('menuitemradio')
    expect(items.map((item) => item.textContent?.trim())).toEqual([
      'd2', 'd4', 'd6', 'd8', 'd10', 'd12', 'd20',
    ])
    expect(within(menu).getByRole('menuitemradio', { name: 'd8' })).toHaveAttribute(
      'aria-checked',
      'true',
    )
    for (const die of [2, 4, 6, 10, 12, 20]) {
      expect(within(menu).getByRole('menuitemradio', { name: `d${die}` })).toHaveAttribute(
        'aria-checked',
        'false',
      )
    }
  })

  it('drives the menu from the scoped ladder when die-state is present', async () => {
    const user = userEvent.setup()
    renderHeader({
      currentDie: 4,
      dieState: { die: 8, ladder: [4, 8], default_die: 6, last_roll: null },
    })
    const { trigger, menu } = await openSizeMenu(user)

    // The scoped die wins over the currentDie prop, as before.
    expect(trigger).toHaveAccessibleName('Current die d8')
    expect(within(menu).getAllByRole('menuitemradio').map((item) => item.textContent?.trim())).toEqual([
      'd4', 'd8',
    ])
  })

  it('calls onSetDie exactly once for a different size and stays out of the reset dialog', async () => {
    const user = userEvent.setup()
    const onSetDie = vi.fn()
    const onOpenDieModal = vi.fn()
    renderHeader({ onSetDie, onOpenDieModal })
    const { trigger, menu } = await openSizeMenu(user)

    await user.click(within(menu).getByRole('menuitemradio', { name: 'd20' }))

    expect(onSetDie).toHaveBeenCalledTimes(1)
    expect(onSetDie).toHaveBeenCalledWith(20)
    expect(onOpenDieModal).not.toHaveBeenCalled()
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('does not request the checked size again when it is re-picked', async () => {
    const user = userEvent.setup()
    const onSetDie = vi.fn()
    renderHeader({ onSetDie })
    const { trigger, menu } = await openSizeMenu(user)

    await user.click(within(menu).getByRole('menuitemradio', { name: 'd6' }))

    expect(onSetDie).not.toHaveBeenCalled()
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('keeps the authoritative die while a set-die request is pending or fails', async () => {
    const user = userEvent.setup()
    const onSetDie = vi.fn()
    const { rerender, props } = renderHeader({ onSetDie })
    const { menu } = await openSizeMenu(user)

    // The mocked handler never commits a new die (pending, then failed):
    // the header has no local copy, so the trigger must keep showing d6.
    await user.click(within(menu).getByRole('menuitemradio', { name: 'd20' }))
    expect(onSetDie).toHaveBeenCalledTimes(1)
    expect(screen.getByTestId('roll-die-size-trigger')).toHaveAccessibleName('Current die d6')

    // While pending, every choice is disabled and cannot fire a request.
    rerender(
      <MemoryRouter>
        <RollHeader {...props} setDiePending />
      </MemoryRouter>,
    )
    const pending = await openSizeMenu(user)
    for (const item of within(pending.menu).getAllByRole('menuitemradio')) {
      expect(item).toHaveAttribute('aria-disabled', 'true')
    }
    await user.click(within(pending.menu).getByRole('menuitemradio', { name: 'd2' }))
    expect(onSetDie).toHaveBeenCalledTimes(1)
    expect(screen.getByTestId('roll-die-size-trigger')).toHaveAccessibleName('Current die d6')
  })

  it('supports arrow/Home/End navigation and Escape restores focus to the trigger', async () => {
    const user = userEvent.setup()
    const onSetDie = vi.fn()
    renderHeader({ onSetDie })
    const trigger = screen.getByTestId('roll-die-size-trigger')

    trigger.focus()
    await user.keyboard('{ArrowDown}')
    const menu = await screen.findByRole('menu')
    // A keyboard open starts navigation on the checked (current) size.
    expect(document.activeElement).toBe(
      within(menu).getByRole('menuitemradio', { name: 'd6' }),
    )

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(
      within(menu).getByRole('menuitemradio', { name: 'd8' }),
    )
    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(
      within(menu).getByRole('menuitemradio', { name: 'd6' }),
    )
    await user.keyboard('{End}')
    expect(document.activeElement).toBe(
      within(menu).getByRole('menuitemradio', { name: 'd20' }),
    )
    await user.keyboard('{Home}')
    expect(document.activeElement).toBe(
      within(menu).getByRole('menuitemradio', { name: 'd2' }),
    )

    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(trigger)
    expect(onSetDie).not.toHaveBeenCalled()
  })

  it('selects with the keyboard and restores focus to the trigger', async () => {
    const user = userEvent.setup()
    const onSetDie = vi.fn()
    renderHeader({ onSetDie })
    const trigger = screen.getByTestId('roll-die-size-trigger')

    trigger.focus()
    await user.keyboard('{ArrowDown}')
    await user.keyboard('{ArrowDown}')
    await user.keyboard('{Enter}')

    expect(onSetDie).toHaveBeenCalledTimes(1)
    expect(onSetDie).toHaveBeenCalledWith(8)
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('follows the authoritative die when die-state updates after a commit', async () => {
    const user = userEvent.setup()
    const { rerender, props } = renderHeader()
    expect(screen.getByTestId('roll-die-size-trigger')).toHaveAccessibleName('Current die d6')

    rerender(
      <MemoryRouter>
        <RollHeader
          {...props}
          currentDie={20}
          dieState={{ die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null }}
        />
      </MemoryRouter>,
    )
    const trigger = screen.getByTestId('roll-die-size-trigger')
    expect(trigger).toHaveAccessibleName('Current die d20')
    expect(trigger).toHaveTextContent('d20')

    const { menu } = await openSizeMenu(user)
    expect(within(menu).getByRole('menuitemradio', { name: 'd20' })).toHaveAttribute(
      'aria-checked',
      'true',
    )
    expect(within(menu).getByRole('menuitemradio', { name: 'd6' })).toHaveAttribute(
      'aria-checked',
      'false',
    )
  })

  it('keeps Reset Dice as its own dialog action, separate from size selection', async () => {
    const user = userEvent.setup()
    const onOpenDieModal = vi.fn()
    renderHeader({ onOpenDieModal })

    await user.click(screen.getByRole('button', { name: 'Reset Dice' }))
    expect(onOpenDieModal).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('menu')).toBeNull()
  })
})
