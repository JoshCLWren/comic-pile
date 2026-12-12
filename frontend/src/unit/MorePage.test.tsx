import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import MorePage from '../pages/MorePage'

describe('MorePage', () => {
  it('shows grouped entry points for management, settings and help', () => {
    render(<MemoryRouter><MorePage /></MemoryRouter>)
    expect(screen.getByRole('heading', { name: 'More' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /^Creators/ })).toHaveAttribute('href', '/creators')
    expect(screen.getByRole('link', { name: /Duplicate reconciliation/i })).toHaveAttribute('href', '/duplicate-reconciliation')
    expect(screen.getByRole('link', { name: /CBL sources/i })).toHaveAttribute('href', '/cbl-sources')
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
    expect(screen.getByRole('heading', { level: 2, name: 'Management' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 2, name: 'Account & help' })).toBeInTheDocument()
    for (const heading of screen.getAllByRole('heading', { level: 2 })) {
      expect(heading.className).not.toMatch(/uppercase|tracking-/)
    }
  })

  it('does not render a navigation eyebrow above the page heading', () => {
    render(<MemoryRouter><MorePage /></MemoryRouter>)

    expect(screen.queryByText('Navigation')).not.toBeInTheDocument()
  })
})
