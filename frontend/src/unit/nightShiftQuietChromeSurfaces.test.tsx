/**
 * Night Shift A2 quiet chrome on shared secondary surfaces (#6043).
 *
 * Applies the shared `.action-quiet` treatment to supporting controls that the
 * first A2 pass did not reach: History recovery/reset, creator view mode,
 * dialogs, utility rows and public utility links. Behavior, accessible names
 * and callbacks stay intact while the surface becomes unfilled and token-bound.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import PositionSlider from '../components/PositionSlider'
import { HistorySecondaryButton } from '../pages/HistoryFilters'
import { ViewModeToggle } from '../pages/creators/CreatorBrowseControls'

function readSource(relativePath: string): string {
  return readFileSync(resolve(process.cwd(), relativePath), 'utf8')
}

describe('shared quiet secondary surfaces (#6043)', () => {
  it('renders the History recovery control with the shared quiet action', () => {
    const onClick = vi.fn()
    render(<HistorySecondaryButton onClick={onClick}>Clear filters</HistorySecondaryButton>)

    const button = screen.getByRole('button', { name: 'Clear filters' })
    expect(button.className).toContain('action-quiet')
    expect(button.className).toContain('min-h-11')
    expect(button.className).not.toContain('bg-[var(--theme-bg-hover)]')

    fireEvent.click(button)
    expect(onClick).toHaveBeenCalledTimes(1)
  })

  it('keeps the disabled History control inert', () => {
    const onClick = vi.fn()
    render(
      <HistorySecondaryButton onClick={onClick} disabled>
        Reset
      </HistorySecondaryButton>,
    )

    const button = screen.getByRole('button', { name: 'Reset' })
    expect(button).toBeDisabled()
    fireEvent.click(button)
    expect(onClick).not.toHaveBeenCalled()
  })

  it('selects a creator view mode with a restrained accent fill, not solid primary', () => {
    const onChange = vi.fn()
    render(<ViewModeToggle mode="browse" onChange={onChange} />)

    const browse = screen.getByRole('button', { name: 'Browse' })
    const discover = screen.getByRole('button', { name: 'Discover' })

    expect(browse).toHaveAttribute('aria-pressed', 'true')
    expect(browse.className).toContain('bg-[var(--theme-bg-hover)]')
    expect(browse.className).toContain('text-[var(--theme-comic-accent)]')
    expect(browse.className).not.toContain('bg-[var(--theme-primary-action)]')

    expect(discover).toHaveAttribute('aria-pressed', 'false')
    expect(discover.className).toContain('action-quiet')

    fireEvent.click(discover)
    expect(onChange).toHaveBeenCalledWith('discover')
  })

  it('keeps the position dialog cancel quiet and confirm primary', () => {
    const threads = [
      { id: 1, title: 'First', queue_position: 1 },
      { id: 2, title: 'Second', queue_position: 2 },
    ]
    render(
      <PositionSlider
        threads={threads}
        currentThread={threads[0]}
        onPositionSelect={vi.fn()}
        onCancel={vi.fn()}
      />,
    )

    const cancel = screen.getByTestId('position-slider-cancel')
    const confirm = screen.getByTestId('position-slider-confirm')

    expect(cancel.className).toContain('action-quiet')
    expect(confirm.className).toContain('bg-[var(--theme-primary-action)]')
    expect(confirm.className).not.toContain('bg-[var(--theme-bg-hover)]')
  })
})

describe('quiet secondary source contract (#6043)', () => {
  it('keeps the landing demo link quiet while the primary call to action stays loud', () => {
    const landing = readSource('src/pages/LandingPage.tsx')
    const demo = landing.slice(landing.indexOf('data-landing-try-demo'))
    expect(demo.slice(0, 200)).toContain('action-quiet')
    expect(demo.slice(0, 200)).not.toContain('bg-[var(--theme-bg-hover)]')
  })

  it('does not restore filled utility buttons on the identity inbox', () => {
    const inbox = readSource('src/pages/IdentityInboxPage.tsx')
    expect(inbox).not.toContain('bg-[var(--theme-bg-hover)] px-3 py-1.5')
  })

  it('removes the decorative rating glow while keeping the rating type scale', () => {
    const css = readSource('src/styles.css')
    const start = css.indexOf('#rating-value {')
    const ratingBlock = css.slice(start, start + 200)
    expect(ratingBlock).toContain('font-weight: 900;')
    expect(ratingBlock).not.toContain('text-shadow')
  })
})
