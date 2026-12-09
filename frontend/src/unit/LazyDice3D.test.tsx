import { render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import LazyDice3D from '../components/LazyDice3D'

const pending = new Promise<never>(() => {})

// Resolve by default so the existing lazy-load assertion still covers the real
// child; tests that need the Suspense fallback flip this flag.
let diceSuspends = false

vi.mock('../components/Dice3D', () => ({
  default: () => {
    if (diceSuspends) throw pending
    return <div data-testid="dice-3d" />
  },
}))

it('renders lazy dice component', async () => {
  diceSuspends = false
  render(<LazyDice3D sides={6} value={1} />)
  expect(await screen.findByTestId('dice-3d')).toBeInTheDocument()
})

it('keeps the suspense fallback transparent outside the die silhouette', async () => {
  diceSuspends = true
  render(<LazyDice3D sides={6} value={1} />)
  const fallback = await screen.findByTestId('lazy-dice-fallback')
  const ring = screen.getByTestId('lazy-dice-fallback-ring')

  // A filled disc used to paint a dark shape outside the die silhouette while
  // the 3D chunk loaded (#6045 owner regression).
  expect(fallback.className).not.toMatch(/(^|\s)bg-/)
  expect(ring.className).toContain('border-dashed')
  expect(ring.className).not.toMatch(/(^|\s)bg-/)
  // The placeholder only pulses for real loading and stops under reduced motion.
  expect(ring.className).toContain('motion-reduce:animate-none')
})
