/**
 * Issue #6941: the delivered selector, Filters and overflow assemble into one
 * idle toolbar row — heading left, current die, Filters and overflow right —
 * so the compact status line can sit immediately below it and the dice stage
 * keeps the viewport. The rating header never carries the Filters control.
 */
import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'

import { RollHeader } from '../pages/RollPage/components/RollHeader'

function renderHeader(overrides: Partial<React.ComponentProps<typeof RollHeader>> = {}) {
  const props = {
    currentDie: 6,
    pool: [{ id: 1, title: 'Saga' }],
    isRatingView: false,
    setDiePending: false,
    onSetDie: vi.fn(),
    onOpenOverride: vi.fn(),
    onOpenDieModal: vi.fn(),
    onShuffle: vi.fn(),
    filters: (
      <button type="button" data-testid="toolbar-filters">
        Filters
      </button>
    ),
    ...overrides,
  }
  render(
    <MemoryRouter>
      <RollHeader {...props} />
    </MemoryRouter>,
  )
  return props
}

describe('Roll idle toolbar assembly (#6941)', () => {
  it('shows heading, die selector, Filters and overflow once, in toolbar order', () => {
    renderHeader()

    expect(screen.getByRole('heading', { name: 'Roll' })).toBeInTheDocument()
    const dieTrigger = screen.getByTestId('roll-die-size-trigger')
    const filters = screen.getByTestId('toolbar-filters')
    const overflow = screen.getByTestId('roll-header-overflow')

    for (const [before, after] of [
      [dieTrigger, filters],
      [filters, overflow],
    ] as const) {
      expect(
        before.compareDocumentPosition(after) & Node.DOCUMENT_POSITION_FOLLOWING,
        'die, then Filters, then overflow',
      ).toBeTruthy()
    }
    // One compact row: no second full-width wrapped controls band.
    const header = screen.getByTestId('roll-header')
    expect(header.textContent).toContain('Filters')
    expect(screen.getAllByTestId('toolbar-filters')).toHaveLength(1)
  })

  it('keeps Filters out of the rating header', () => {
    renderHeader({ isRatingView: true, onBackToQueue: vi.fn() })

    expect(screen.queryByTestId('toolbar-filters')).not.toBeInTheDocument()
    expect(screen.getByTestId('roll-back-to-queue')).toBeInTheDocument()
  })

  it('renders the idle row without a Filters node when none is supplied', () => {
    renderHeader({ filters: undefined })

    expect(screen.getByTestId('roll-die-size-trigger')).toBeInTheDocument()
    expect(screen.getByTestId('roll-header-overflow')).toBeInTheDocument()
  })
})
