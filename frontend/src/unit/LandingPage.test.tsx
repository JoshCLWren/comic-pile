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

  it('leads with the verb-led H1 "Let the dice pick your next read."', () => {
    renderLanding()
    expect(
      screen.getByRole('heading', {
        level: 1,
        name: 'Let the dice pick your next read.',
      }),
    ).toBeInTheDocument()
  })

  it('does not render the decorative Cover-first reading eyebrow or a second Start your stack CTA', () => {
    renderLanding()
    expect(screen.queryByText(/Cover-first reading/i)).not.toBeInTheDocument()
    expect(
      screen.queryByRole('heading', { name: /Start your stack/i }),
    ).not.toBeInTheDocument()
  })

  it('explains the roll mechanic as a single ordered list of three steps', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    const list = within(howItWorks).getByRole('list')
    expect(list).toBeInTheDocument()
    expect(within(list).getAllByRole('listitem')).toHaveLength(3)
    expect(within(howItWorks).getByRole('heading', { name: /Build your queue/ })).toBeInTheDocument()
    expect(
      within(howItWorks).getByRole('heading', { name: /Roll for your next read/ }),
    ).toBeInTheDocument()
    expect(
      within(howItWorks).getByRole('heading', { name: /Read, rate, repeat/ }),
    ).toBeInTheDocument()
  })

  it('states the shipped rating range and rating threshold', () => {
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

  it('offers the live demo with data-landing-try-demo and a register path', () => {
    renderLanding()
    expect(screen.getByRole('link', { name: /Try the live demo/i })).toHaveAttribute(
      'data-landing-try-demo',
      'true',
    )
    expect(screen.getByRole('link', { name: /create your queue/i })).toHaveAttribute(
      'href',
      '/register',
    )
  })

  it('routes a first-time visitor to register and offers the sign-in path', () => {
    renderLanding()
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
