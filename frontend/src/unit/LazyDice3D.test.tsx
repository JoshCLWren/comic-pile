import { render, screen } from '../test/renderWithQueryClient'
import { afterEach, expect, it, vi } from 'vitest'

afterEach(() => {
  vi.restoreAllMocks()
})

async function importLazyDice3D() {
  vi.resetModules()
  return (await import('../components/LazyDice3D')).default
}

it('keeps the suspense fallback transparent outside the die silhouette', async () => {
  // Fresh module cache ensures the lazy chunk has not resolved, so the
  // Suspense fallback renders synchronously on first mount.
  const LazyDice3D = await importLazyDice3D()
  render(<LazyDice3D sides={6} value={1} />)
  const fallback = screen.getByTestId('lazy-dice-fallback')
  const ring = screen.getByTestId('lazy-dice-fallback-ring')

  // A filled disc used to paint a dark shape outside the die silhouette while
  // the 3D chunk loaded (#6045 owner regression).
  expect(fallback.className).not.toMatch(/(^|\s)bg-/)
  expect(ring.className).toContain('border-dashed')
  expect(ring.className).not.toMatch(/(^|\s)bg-/)
  // The placeholder only pulses for real loading and stops under reduced motion.
  expect(ring.className).toContain('motion-reduce:animate-none')
})

it('renders lazy dice component', async () => {
  // jsdom has no WebGL, so the real Dice3D renders its exact-identity fallback
  // once the lazy chunk resolves.
  vi.spyOn(console, 'error').mockImplementation(() => {})
  const LazyDice3D = await import('../components/LazyDice3D')
  render(<LazyDice3D.default sides={6} value={1} />)
  expect(await screen.findByTestId('dice-3d-fallback')).toBeInTheDocument()
  expect(screen.queryByTestId('lazy-dice-fallback')).not.toBeInTheDocument()
})
