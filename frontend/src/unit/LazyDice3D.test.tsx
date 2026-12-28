import { render, screen } from '../test/renderWithQueryClient'
import { afterEach, expect, it, vi } from 'vitest'

afterEach(() => {
  vi.restoreAllMocks()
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
