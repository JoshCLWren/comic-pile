import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'

import { DICE_LADDER } from '../components/diceLadder'
import { RollHeader } from '../pages/RollPage/components/RollHeader'

const ACTIVE_FILL = 'bg-[var(--theme-primary-action)]'

const headerBaseProps = {
  currentDie: 6,
  dieSize: 6,
  displayDie: 6 as const,
  snoozedThreads: [],
  pool: [],
  isRatingView: false,
  setDiePending: false,
  onSetDie: vi.fn(),
  onOpenOverride: vi.fn(),
  onOpenDieModal: vi.fn(),
}

function renderHeader(currentDie = 6) {
  return render(
    <MemoryRouter>
      <RollHeader {...headerBaseProps} currentDie={currentDie} />
    </MemoryRouter>,
  )
}

async function openDieMenu() {
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: /^current die d\d+$/i }))
  return screen.findByRole('menu', { name: /^current die d\d+$/i })
}

describe('roll-mode control group (issue #2304): visual state grammar', () => {
  // #6937 supersedes the old phone-only solid die button: the one die-size
  // trigger is a quiet outlined menu trigger at every width, so no header
  // control carries the solid active fill merely for showing the die.
  it('renders the die as one quiet outlined trigger, never the solid active fill', () => {
    renderHeader(4)

    const dieControl = screen.getByRole('button', { name: /^current die d4$/i })
    expect(dieControl).toHaveAttribute('aria-haspopup', 'menu')
    expect(dieControl).toHaveTextContent('d4')
    expect(dieControl.className).toContain('bg-[var(--theme-bg-panel)]')
    expect(dieControl.className).toContain('border-[var(--theme-border)]')
    expect(dieControl.className).not.toContain(ACTIVE_FILL)

    const moreActions = screen.getByRole('button', { name: 'More Roll actions' })
    expect(moreActions.className).not.toContain(ACTIVE_FILL)
  })

  it('keeps Pick manually inside the quiet More Roll actions menu, never a selected state (#6939)', () => {
    renderHeader()

    expect(screen.queryByRole('button', { name: /pick manually/i })).not.toBeInTheDocument()
    const moreActions = screen.getByRole('button', { name: 'More Roll actions' })
    expect(moreActions).toHaveAttribute('aria-haspopup', 'menu')
    expect(moreActions).toHaveAttribute('aria-expanded', 'false')
    expect(moreActions.className).not.toContain(ACTIVE_FILL)
  })
})

describe('roll-mode control group (issue #2304): accessible active-mode state', () => {
  it('checks only the current die in the size menu and renders no Auto segment (#4353)', async () => {
    renderHeader(4)

    expect(screen.queryByRole('button', { name: 'Auto' })).toBeNull()
    const menu = await openDieMenu()
    expect(within(menu).getByRole('menuitemradio', { name: 'd4' })).toHaveAttribute(
      'aria-checked',
      'true',
    )
    expect(screen.queryByRole('button', { name: 'Auto' })).toBeNull()
  })

  it('checks the event-derived die after a manual choice, with no sticky mode (#4279)', async () => {
    render(
      <MemoryRouter>
        <RollHeader {...headerBaseProps} currentDie={8} />
      </MemoryRouter>,
    )

    expect(screen.queryByRole('button', { name: 'Auto' })).toBeNull()
    const menu = await openDieMenu()
    expect(within(menu).getByRole('menuitemradio', { name: 'd8' })).toHaveAttribute(
      'aria-checked',
      'true',
    )

    for (const die of DICE_LADDER) {
      if (die === 8) continue
      expect(within(menu).getByRole('menuitemradio', { name: `d${die}` })).toHaveAttribute(
        'aria-checked',
        'false',
      )
    }
  })

  it('names the die-size trigger for the current die without a mode suffix', () => {
    renderHeader(4)
    expect(screen.getByRole('button', { name: 'Current die d4' })).toBeInTheDocument()
  })
})
