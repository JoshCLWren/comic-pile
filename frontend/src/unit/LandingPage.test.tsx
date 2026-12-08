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

function linkTreatments(container: HTMLElement): string[] {
  return Array.from(container.querySelectorAll('a')).map(
    (anchor) => anchor.getAttribute('class') ?? '',
  )
}

describe('LandingPage product voice (issue #2928)', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('leads with a verb-led H1 naming the outcome for the reader', () => {
    renderLanding()
    const headings = screen.getAllByRole('heading', { level: 1 })
    expect(headings).toHaveLength(1)
    expect(headings[0]).toHaveTextContent('Let the dice pick your next read.')
    expect(screen.getByText('Comic Pile · Roll to read. Rotate your stack.')).toBeInTheDocument()
  })

  it('drops the decorative hero eyebrow, the redundant tagline and the second CTA panel', () => {
    renderLanding()
    expect(screen.queryByText('Cover-first reading')).not.toBeInTheDocument()
    expect(screen.queryByText('Let the dice decide what comes next.')).not.toBeInTheDocument()
    expect(screen.queryByText('Start your stack')).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'About Comic Pile' })).not.toBeInTheDocument()
  })

  it('explains the roll mechanic as one ordered list of concrete steps', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    const steps = within(howItWorks).getAllByRole('list')
    expect(steps).toHaveLength(1)
    const items = within(howItWorks).getAllByRole('listitem')
    expect(items).toHaveLength(3)
    expect(items[0]).toHaveTextContent(/build your queue/i)
    expect(items[1]).toHaveTextContent(/roll for your next read/i)
    expect(items[2]).toHaveTextContent(/read, rate, repeat/i)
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

  it('keeps the maintainer identity in the page footer', () => {
    renderLanding()
    const footer = screen.getByRole('contentinfo')
    expect(footer).toHaveTextContent(/personal open-source project maintained by/i)
    expect(footer).toHaveTextContent(/MIT-licensed/i)
    expect(within(footer).getByRole('link', { name: 'Josh' })).toHaveAttribute(
      'href',
      'https://github.com/JoshCLWren',
    )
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

  it('offers the live demo once, under the shared quiet-action role', () => {
    renderLanding()
    const demoTargets = screen.getAllByRole('link', { name: /try the live demo/i })
    expect(demoTargets).toHaveLength(1)
    const demo = demoTargets[0]
    expect(demo).toHaveAttribute('href', '/demo')
    expect(demo).toHaveAttribute('data-landing-try-demo')
    expect(demo.getAttribute('class')).toContain('action-quiet')
  })

  it('keeps in-copy text links legible with underline-on-hover and a focus-visible ring', () => {
    const { container } = renderLanding()
    const opacityLinks = Array.from(container.querySelectorAll('a')).filter((anchor) =>
      (anchor.getAttribute('class') ?? '').includes('hover:opacity-'),
    )
    expect(opacityLinks).toHaveLength(0)

    for (const name of ['Sign in', 'Josh', 'Source on GitHub']) {
      const link = screen.getByRole('link', { name })
      const className = link.getAttribute('class') ?? ''
      expect(className).toMatch(/hover:underline/)
      expect(className).toMatch(/focus-visible:ring-2/)
    }
  })
})