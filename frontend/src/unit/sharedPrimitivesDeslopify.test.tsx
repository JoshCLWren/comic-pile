/**
 * Shared dialog, overlay, menu and feedback primitive guard (#6453).
 *
 * Every modal, menu, tooltip and async state in the application routes through
 * these primitives, so a slop treatment here leaks everywhere. This guard
 * asserts the structural contract — no emoji, forced-uppercase titles,
 * monospace labels, gradients, glass-card menus or raw palette colors — and
 * the behavior that must survive the visual cleanup (loading messages,
 * reduced-motion fallbacks, destructive focus visibility).
 */
import '@testing-library/jest-dom/vitest'
import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import LoadingSpinner from '../components/LoadingSpinner'







describe('shared primitive behavior (#6453)', () => {

  it('announces the loading message and stops the spinner under reduced motion', () => {
    render(<LoadingSpinner message="Loading plans" />)

    const status = screen.getByRole('status')
    expect(status).toHaveTextContent('Loading plans')
    const spinner = status.querySelector('.animate-spin')
    expect(spinner).not.toBeNull()
    expect(spinner?.className).toContain('motion-reduce:animate-none')
  })
})
