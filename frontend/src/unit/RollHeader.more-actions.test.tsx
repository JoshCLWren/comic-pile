/**
 * Issue #6939: Reset Dice, Pick manually and Shuffle My Comics share one
 * accessible More Roll actions menu at every width. Each item opens its
 * existing dialog through the page handler; opening or closing the menu
 * calls nothing.
 */
import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'

import { RollHeader } from '../pages/RollPage/components/RollHeader'
import type { RollPoolThread } from '../types/roll'

const POOL: RollPoolThread[] = [
  { id: 1, title: 'Saga' },
  { id: 2, title: 'Paper Girls' },
]

function renderHeader(overrides: Partial<React.ComponentProps<typeof RollHeader>> = {}) {
  const props = {
    currentDie: 6,
    pool: POOL,
    isRatingView: false,
    setDiePending: false,
    onSetDie: vi.fn(),
    onOpenOverride: vi.fn(),
    onOpenDieModal: vi.fn(),
    onShuffle: vi.fn(),
    ...overrides,
  }
  render(
    <MemoryRouter>
      <RollHeader {...props} />
    </MemoryRouter>,
  )
  return props
}

async function openMoreActions(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'More Roll actions' }))
  return screen.findByRole('menu', { name: 'More Roll actions' })
}

describe('Roll More Roll actions menu (#6939)', () => {
  it('replaces the standalone idle buttons with exactly three named actions', async () => {
    const user = userEvent.setup()
    renderHeader()

    expect(screen.getAllByRole('button', { name: 'More Roll actions' })).toHaveLength(1)
    for (const name of ['Reset Dice', 'Pick manually', 'Shuffle My Comics']) {
      expect(screen.queryByRole('button', { name })).not.toBeInTheDocument()
    }

    const menu = await openMoreActions(user)
    const items = within(menu).getAllByRole('menuitem')
    expect(items.map((item) => item.textContent)).toEqual([
      expect.stringContaining('Reset Dice'),
      expect.stringContaining('Pick manually'),
      expect.stringContaining('Shuffle My Comics'),
    ])
    expect(within(menu).getByRole('menuitem', { name: /Shuffle My Comics/ })).toHaveTextContent(
      'Randomizes all of My Comics.',
    )
  })

  it('opens each existing dialog once and never mutates on open or Escape', async () => {
    const user = userEvent.setup()
    const props = renderHeader()

    await openMoreActions(user)
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu', { name: 'More Roll actions' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'More Roll actions' })).toHaveFocus()
    expect(props.onOpenDieModal).not.toHaveBeenCalled()
    expect(props.onOpenOverride).not.toHaveBeenCalled()
    expect(props.onShuffle).not.toHaveBeenCalled()
    expect(props.onSetDie).not.toHaveBeenCalled()

    for (const [name, handler] of [
      [/Reset Dice/, props.onOpenDieModal],
      [/Pick manually/, props.onOpenOverride],
      [/Shuffle My Comics/, props.onShuffle],
    ] as const) {
      const menu = await openMoreActions(user)
      await user.click(within(menu).getByRole('menuitem', { name }))
      expect(handler).toHaveBeenCalledTimes(1)
    }
    expect(props.onSetDie).not.toHaveBeenCalled()
  })

  it('disables reset while a die write is pending and shuffle while pending or under two series', async () => {
    const user = userEvent.setup()
    renderHeader({ setDiePending: true, shufflePending: true })
    const menu = await openMoreActions(user)
    expect(within(menu).getByRole('menuitem', { name: /Reset Dice/ })).toHaveAttribute('aria-disabled', 'true')
    expect(within(menu).getByRole('menuitem', { name: /Shuffle My Comics/ })).toHaveAttribute('aria-disabled', 'true')
    expect(within(menu).getByRole('menuitem', { name: /Pick manually/ })).not.toHaveAttribute('aria-disabled', 'true')
    await user.keyboard('{Escape}')
  })

  it('disables Shuffle My Comics when fewer than two series are in play', async () => {
    const user = userEvent.setup()
    renderHeader({ pool: [POOL[0]] })
    const menu = await openMoreActions(user)
    expect(within(menu).getByRole('menuitem', { name: /Shuffle My Comics/ })).toHaveAttribute('aria-disabled', 'true')
  })

  it('keeps the rating header to the queue exit, with Pick manually owned by the result Manage menu (#7543)', () => {
    renderHeader({ isRatingView: true, onBackToQueue: vi.fn() })
    expect(screen.queryByRole('button', { name: 'More Roll actions' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Pick manually' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Go to My Comics' })).toBeInTheDocument()
    expect(screen.getByTestId('roll-back-to-queue')).toBeInTheDocument()
  })
})
