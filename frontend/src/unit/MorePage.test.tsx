import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import MorePage from '../pages/MorePage'

describe('MorePage', () => {
  it('shows grouped entry points for management, settings and help', () => {
    render(<MemoryRouter><MorePage /></MemoryRouter>)
    expect(screen.getByRole('heading', { name: 'More' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /^Creators/ })).toHaveAttribute('href', '/creators')
    expect(screen.getByRole('link', { name: /Identity Inbox/i })).toHaveAttribute('href', '/identity-inbox')
    expect(screen.getByRole('link', { name: /Duplicate reconciliation/i })).toHaveAttribute('href', '/duplicate-reconciliation')
    expect(screen.getByRole('link', { name: /CBL sources/i })).toHaveAttribute('href', '/cbl-sources')
    expect(screen.getByRole('link', { name: /Settings/i })).toHaveAttribute('href', '/settings')
    expect(screen.getByRole('link', { name: /What's New/i })).toHaveAttribute('href', '/whats-new')
    expect(screen.getByRole('link', { name: /Glossary & help/i })).toHaveAttribute('href', '/glossary')
    expect(screen.getByRole('link', { name: /Public demo/i })).toHaveAttribute('href', '/demo')
  })
})
