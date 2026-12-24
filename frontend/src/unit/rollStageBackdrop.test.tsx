/**
 * Issue #6662 — static comic-print backdrop for the desktop idle Roll stage.
 *
 * The backdrop is presentation-only: it must be decorative, pointer-inert and
 * invisible to assistive tech, stay in place through a roll instead of blanking
 * the stage (#6936), and derive its treatment from the active Night Shift
 * semantic tokens (no images, animation, timers or forced palette). The die
 * button stays the only trigger.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import type { RollPoolThread } from '../types/roll'
import { RollStage } from '../pages/RollPage/components/RollStage'

const CSS = readFileSync(resolve(__dirname, '../roll-stage.css'), 'utf8')

const pool: RollPoolThread[] = [{ id: 1, title: 'Alpha', issue_id: 100 }]

function renderStage(isRolling: boolean, onRoll?: () => void) {
  return render(
    <RollStage
      pool={pool}
      cardByIssueId={new Map()}
      dieSlot={
        <button type="button" data-testid="measured-die" onClick={onRoll}>
          die
        </button>
      }
      selectedThreadId={null}
      isRolling={isRolling}
      onThreadClick={vi.fn()}
    />,
  )
}

describe('Roll stage backdrop (#6662)', () => {
  it('renders a decorative, inert backdrop that survives a roll (#6936)', () => {
    const onRoll = vi.fn()
    const { rerender } = renderStage(false, onRoll)

    const backdrop = screen.getByTestId('roll-stage-backdrop')
    expect(backdrop).toHaveAttribute('aria-hidden', 'true')
    expect(backdrop).toHaveClass('roll-stage-backdrop')
    // Decorative only: no semantics, focusability, text or interactive content.
    expect(backdrop.tagName).toBe('DIV')
    expect(backdrop).not.toHaveAttribute('role')
    expect(backdrop).not.toHaveAttribute('tabindex')
    expect(backdrop).toBeEmptyDOMElement()

    // The die remains the sole roll trigger and stays clickable above it.
    fireEvent.click(screen.getByTestId('measured-die'))
    expect(onRoll).toHaveBeenCalledTimes(1)

    rerender(
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={
          <button type="button" data-testid="measured-die">
            die
          </button>
        }
        selectedThreadId={null}
        isRolling
        onThreadClick={vi.fn()}
      />,
    )
    // The same backdrop node stays painted while the die rolls: the stage
    // must not blank out around the die (#6936).
    const rollingBackdrop = screen.getByTestId('roll-stage-backdrop')
    expect(rollingBackdrop).toBe(backdrop)
    expect(rollingBackdrop).toHaveAttribute('aria-hidden', 'true')
    expect(rollingBackdrop).toBeEmptyDOMElement()
  })

  it('keeps the backdrop a static, theme-derived CSS treatment below the controls', () => {
    const desktopStart = CSS.indexOf('@media (min-width: 768px)')
    expect(desktopStart).toBeGreaterThanOrEqual(0)
    const backdropBlock = CSS.slice(
      CSS.indexOf('.roll-stage-backdrop', desktopStart),
      CSS.indexOf('.roll-die-hero,', desktopStart),
    )

    expect(backdropBlock).toContain('pointer-events: none')
    expect(backdropBlock).toContain('position: absolute')
    expect(backdropBlock).toContain('inset: 0')
    // Spotlight centered on the die, halftone dots, and an ink wash — all
    // derived from active semantic tokens, never a forced palette or asset.
    expect(backdropBlock).toContain('radial-gradient(')
    expect(backdropBlock).toContain('at 50% 42%')
    expect(backdropBlock).toContain('circle')
    expect(backdropBlock).toContain('14px 14px')
    expect(backdropBlock).toContain('linear-gradient(')
    expect(backdropBlock).toContain('var(--theme-bg-hover)')
    expect(backdropBlock).toContain('var(--theme-bg-panel)')
    expect(backdropBlock).toContain('var(--theme-bg-page)')
    expect(backdropBlock).toContain('var(--theme-text-muted)')
    expect(backdropBlock).not.toMatch(/#[0-9a-fA-F]{3,8}\b/)
    expect(backdropBlock).not.toContain('url(')
    expect(backdropBlock).not.toContain('animation')
    // Halftone/wash fade out before the bottom controls.
    expect(backdropBlock).toContain('mask-image: linear-gradient(180deg, black 55%, transparent 85%)')
  })

  it('keeps the narrow idle treatment local and inert', () => {
    const phoneBlock = CSS.slice(
      CSS.indexOf('@media (max-width: 767px)'),
      CSS.indexOf('.roll-die-hero,', CSS.indexOf('@media (max-width: 767px)')),
    )
    expect(phoneBlock).toContain('display: block')
    expect(phoneBlock).toContain('pointer-events: none')
    expect(phoneBlock).toContain('var(--theme-bg-hover)')
    expect(phoneBlock).toContain('var(--theme-text-muted)')
    expect(phoneBlock).not.toContain('url(')
  })
})
