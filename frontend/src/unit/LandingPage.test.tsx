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

describe('LandingPage product voice (issue #2928, deslopified in #6400)', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('leads with exactly one verb-led H1 and no decorative hero eyebrow', () => {
    renderLanding()
    const headings = screen.getAllByRole('heading', { level: 1 })
    expect(headings).toHaveLength(1)
    expect(headings[0]).toHaveTextContent('Let the dice pick your next read.')
    expect(screen.queryByText('Cover-first reading')).not.toBeInTheDocument()
    expect(screen.queryByText('Let the dice decide what comes next.')).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: /start your stack/i })).not.toBeInTheDocument()
    expect(screen.queryByText('Start your stack')).not.toBeInTheDocument()
  })

  it('explains the roll mechanic as one ordered list rather than bordered cards', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    const steps = within(howItWorks).getByRole('list')
    expect(steps.tagName).toBe('OL')
    expect(within(steps).getAllByRole('listitem')).toHaveLength(3)
    expect(within(steps).getByText(/1\. Build your queue/)).toBeInTheDocument()
    expect(within(steps).getByText(/2\. Roll for your next read/)).toBeInTheDocument()
    expect(within(steps).getByText(/3\. Read, rate, repeat/)).toBeInTheDocument()
    expect(within(steps).queryByRole('article')).not.toBeInTheDocument()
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

  it('offers the live demo with a stable hook and the shared quiet action role', () => {
    renderLanding()
    const demo = screen.getByRole('link', { name: 'Try the live demo' })
    expect(demo).toHaveAttribute('href', '/demo')
    expect(demo).toHaveAttribute('data-landing-try-demo')
    expect(demo).toHaveClass('action-quiet')
  })

  it('merges maintainer identity into the footer with a single source link', () => {
    renderLanding()
    const footer = screen.getByRole('contentinfo')
    expect(within(footer).getByText(/maintained by/i)).toBeInTheDocument()
    const sourceLinks = within(footer).getAllByRole('link', { name: /source on github/i })
    expect(sourceLinks).toHaveLength(1)
    expect(sourceLinks[0]).toHaveAttribute('href', 'https://github.com/JoshCLWren/comic-pile')
    expect(sourceLinks[0]).toHaveAttribute('rel', 'noreferrer')
  })

  it('uses underline-on-hover and a focus-visible ring for text links, not opacity', () => {
    renderLanding()
    const textLinks = screen.getAllByRole('link').filter((link) =>
      ['/login', 'https://github.com/JoshCLWren', 'https://github.com/JoshCLWren/comic-pile'].includes(
        link.getAttribute('href') ?? '',
      ),
    )
    expect(textLinks).toHaveLength(3)
    for (const link of textLinks) {
      expect(link).toHaveClass('hover:underline')
      expect(link).toHaveClass('focus-visible:ring-2')
      expect(link.className).not.toMatch(/hover:opacity-/)
    }
    expect(document.querySelector('[data-landing-try-demo]')?.className).not.toMatch(/hover:opacity-/)
  })

  it('routes a first-time visitor to register and offers the sign-in path in the hero', () => {
    renderLanding()
    expect(screen.getByRole('link', { name: /create your queue/i })).toHaveAttribute(
      'href',
      '/register',
    )
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/login')
    expect(screen.getByText(/already have an account\?/i)).toBeInTheDocument()
  })

  it('greets a returning visitor without changing the auth routes', () => {
    markReturningVisitor()
    renderLanding()
    expect(screen.getByText('Welcome back')).toBeInTheDocument()
    expect(screen.queryByText(/already have an account\?/i)).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: /create your queue/i })).toHaveAttribute(
      'href',
      '/register',
    )
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/login')
  })
})
