import { render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import LazyDice3D from '../components/LazyDice3D'

const pending = new Promise<never>(() => {})

vi.mock('../components/Dice3D', () => ({
  default: () => {
    throw pending
  },
}))

it('renders lazy dice component', async () => {
  render(<LazyDice3D sides={6} value={1} />)
  expect(await screen.findByTestId('lazy-dice-fallback')).toBeInTheDocument()
})

it('keeps the suspense fallback transparent outside the die silhouette', () => {
  render(<LazyDice3D sides={6} value={1} />)
  const fallback = screen.getByTestId('lazy-dice-fallback')
  const ring = screen.getByTestId('lazy-dice-fallback-ring')

  // A filled disc used to paint a dark shape outside the die silhouette while
  // the 3D chunk loaded (#6045 owner regression).
  expect(fallback.className).not.toMatch(/(^|\s)bg-/)
  expect(ring.className).toContain('border-dashed')
  expect(ring.className).not.toMatch(/(^|\s)bg-/)
})
