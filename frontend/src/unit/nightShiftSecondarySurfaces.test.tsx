import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { describe, expect, it } from 'vitest'

import NotFoundPage from '../pages/NotFoundPage'
import CoverStackHero from '../components/public/CoverStackHero'
describe('Night Shift public shell presentation (#6037)', () => {
  it('keeps the decorative cover stack out of the accessibility tree and uses tokens only', () => {
    const { container } = render(<CoverStackHero />)
    const stack = container.firstElementChild
    expect(stack).toHaveAttribute('aria-hidden', 'true')
    const classes = Array.from(container.querySelectorAll('*'))
      .flatMap((element) => element.getAttribute('class')?.split(' ') ?? [])
      .join(' ')
    expect(classes).toContain('var(--theme-bg-panel)')
    expect(classes).not.toMatch(/#[0-9a-f]{6}/i)
  })

  it('keeps the not-found route on one primary heading with a real recovery link', () => {
    render(
      <MemoryRouter>
        <NotFoundPage />
      </MemoryRouter>,
    )
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1)
    expect(screen.getByRole('heading', { name: 'Page not found' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /Back to Roll/ })).toHaveAttribute('href', '/')
  })

  it('lands retired identity inbox deep links on the canonical Queue view', async () => {
    render(
      <MemoryRouter initialEntries={['/identity-inbox']}>
        <Routes>
          <Route path="/queue" element={<div>Queue maintenance</div>} />
          <Route path="*" element={<NotFoundPage />} />
        </Routes>
      </MemoryRouter>,
    )
    expect(await screen.findByText('Queue maintenance')).toBeInTheDocument()
    expect(screen.queryByText('Page not found')).not.toBeInTheDocument()
  })
})
