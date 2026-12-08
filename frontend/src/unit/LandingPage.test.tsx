import { render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it } from 'vitest'
import LandingPage from '../pages/LandingPage'
import { markReturningVisitor } from '../utils/returningVisitor'

function renderLanding() {
  return render(
    <MemoryRouter>
      <LandingPage />
    </MemoryRouter>,
  )
}

describe('LandingPage product voice (issue #2928)', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('leads with the verb-led headline', () => {
    renderLanding()
    expect(
      screen.getByRole('heading', {
        level: 1,
        name: /let the dice pick your next read\./i,
      }),
    ).toBeInTheDocument()
  })

  it('does not render the Cover-first reading eyebrow', () => {
    renderLanding()
    expect(screen.queryByText(/cover-first reading/i)).not.toBeInTheDocument()
  })

  it('does not render the redundant "Let the dice decide" line', () => {
    renderLanding()
    expect(screen.queryByText(/let the dice decide what comes next/i)).not.toBeInTheDocument()
  })

  it('explains the roll mechanic as an ordered list', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    const list = within(howItWorks).getByRole('list')
    const items = within(list).getAllByRole('listitem')
    expect(items).toHaveLength(3)
    expect(within(items[0]).getByRole('heading', { name: /1\. Build your queue/ })).toBeInTheDocument()
    expect(within(items[1]).getByRole('heading', { name: /2\. Roll for your next read/ })).toBeInTheDocument()
    expect(within(items[2]).getByRole('heading', { name: /3\. Read, rate, repeat/ })).toBeInTheDocument()
  })

  it('states the shipped rating range and rating threshold, not a vague benefit', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    expect(howItWorks).toHaveTextContent(/rate it 0\.5[–-]5\.0/i)
    expect(howItWorks).toHaveTextContent(/4\.0 or higher/i)
  })

  it('describes continuity as a pool gate rather than claiming a crossover boost', () => {
    renderLanding()
    const differentiators = screen.getByRole('region', { name: "Why it's not just a tracker" })
    expect(differentiators).toHaveTextContent(/held out of the pool/i)
    expect(differentiators).not.toHaveTextContent(/get a boost/i)
  })

  it('removes the generic SaaS marketing phrases the issue calls out', () => {
    renderLanding()
    const removedPhrases = [
      /smart tracking/i,
      /join the community/i,
      /in 60 seconds/i,
      /no credit card/i,
      /sign up free/i,
      /dice-driven discovery/i,
    ]
    for (const phrase of removedPhrases) {
      expect(screen.queryByText(phrase)).not.toBeInTheDocument()
    }
  })

  it('consolidates open-source positioning into a single source link', () => {
    renderLanding()
    const sourceLinks = screen.getAllByRole('link', { name: /source on github/i })
    expect(sourceLinks).toHaveLength(1)
    expect(sourceLinks[0]).toHaveAttribute('href', 'https://github.com/JoshCLWren/comic-pile')
    expect(sourceLinks[0]).toHaveAttribute('rel', 'noreferrer')
  })

  it('has a demo action with data-landing-try-demo and "Try the live demo" label', () => {
    renderLanding()
    const demoLink = screen.getByRole('link', { name: /try the live demo/i })
    expect(demoLink).toHaveAttribute('href', '/demo')
    expect(demoLink).toHaveAttribute('data-landing-try-demo')
  })

  it('uses the action-quiet role for the demo link', () => {
    renderLanding()
    const demoLink = screen.getByRole('link', { name: /try the live demo/i })
    expect(demoLink).toHaveClass('action-quiet')
  })

  it('routes a first-time visitor to register and offers the sign-in path', () => {
    renderLanding()
    expect(screen.getByRole('link', { name: /create your queue/i })).toHaveAttribute(
      'href',
      '/register',
    )
    // First-time visitor should see sign-in path in CTA (not returning)
    expect(screen.queryByText(/welcome back/i)).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/login')
  })

  it('greets a returning visitor with sign-in in the hero instead of a second CTA panel', () => {
    markReturningVisitor()
    renderLanding()
    expect(screen.getByText('Welcome back')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/login')
    // No second CTA panel
    expect(screen.queryByRole('heading', { name: /start your stack/i })).not.toBeInTheDocument()
    // Sign in link uses underline-on-hover treatment
    const signInLink = screen.getByRole('link', { name: 'Sign in' })
    expect(signInLink).toHaveClass('underline')
  })

  it('has no hover:opacity-* link treatments', () => {
    renderLanding()
    // Check that links use underline-on-hover instead of hover:opacity-*
    const allLinks = screen.getAllByRole('link')
    for (const link of allLinks) {
      const className = link.className || ''
      // Should not have hover:opacity-* classes
      expect(className).not.toMatch(/hover:opacity-/)
      // Should have underline or similar treatment
      expect(className).toMatch(/underline/)
    }
  })

  it('merges About block into footer', () => {
    renderLanding()
    const footer = screen.getByRole('contentinfo')
    expect(footer).toHaveTextContent(/comic pile is a personal open-source project/i)
    expect(footer).toHaveTextContent(/joshclwren/i)
    expect(footer).toHaveTextContent(/mit-licensed/i)
  })
})