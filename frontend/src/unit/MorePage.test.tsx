import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import MorePage from '../pages/MorePage'

describe('MorePage', () => {
  it('shows grouped entry points for exploration, settings and help', () => {
    render(<MemoryRouter><MorePage /></MemoryRouter>)
    expect(screen.getByRole('heading', { name: 'More' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /^Creators/ })).toHaveAttribute('href', '/creators')
    // CBL sources live in Reading Lists → Discover, not in a separate Management group.
    expect(screen.queryByRole('link', { name: /CBL sources/i })).toBeNull()
    // Reading Plans are retired (#3678); Reading Lists live in the primary navigation.
    expect(screen.queryByRole('link', { name: /Reading Plans/i })).toBeNull()
    expect(screen.getByRole('link', { name: /Settings/i })).toHaveAttribute('href', '/settings')
    expect(screen.getByRole('link', { name: /What's New/i })).toHaveAttribute('href', '/whats-new')
    expect(screen.getByRole('link', { name: /Glossary & help/i })).toHaveAttribute('href', '/glossary')
    expect(screen.getByRole('link', { name: /Public demo/i })).toHaveAttribute('href', '/demo')
  })

  it('renders group titles as plain h2 headings without an eyebrow treatment', () => {
    render(<MemoryRouter><MorePage /></MemoryRouter>)

    expect(screen.getByRole('heading', { level: 2, name: 'Explore' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 2, name: 'Account & help' })).toBeInTheDocument()
    expect(screen.queryByRole('heading', { level: 2, name: 'Management' })).toBeNull()
    for (const heading of screen.getAllByRole('heading', { level: 2 })) {
      expect(heading.className).not.toMatch(/uppercase|tracking-/)
    }
  })

  it('does not render a navigation eyebrow above the page heading', () => {
    render(<MemoryRouter><MorePage /></MemoryRouter>)

    expect(screen.queryByText('Navigation')).not.toBeInTheDocument()
  })
})
