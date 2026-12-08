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

describe('LandingPage product voice (issues #2928, #6400)', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('leads with one verb-led H1 under the sanctioned brand eyebrow', () => {
    renderLanding()
    const h1s = screen.getAllByRole('heading', { level: 1 })
    expect(h1s).toHaveLength(1)
    expect(h1s[0]).toHaveTextContent('Let the dice pick your next read.')
    expect(screen.getByText('Comic Pile · Roll to read. Rotate your stack.')).toBeInTheDocument()
  })

  it('drops the decorative hero eyebrow, the redundant tagline and the second CTA panel', () => {
    renderLanding()
    expect(screen.queryByText('Cover-first reading')).not.toBeInTheDocument()
    expect(screen.queryByText('Let the dice decide what comes next.')).not.toBeInTheDocument()
    expect(screen.queryByText('Start your stack')).not.toBeInTheDocument()
  })

  it('explains the roll mechanic as one ordered list of three steps', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    const list = within(howItWorks).getByRole('list')
    expect(list.tagName).toBe('OL')
    const steps = within(list).getAllByRole('listitem')
    expect(steps).toHaveLength(3)
    expect(within(list).getByRole('heading', { name: 'Build your queue' })).toBeInTheDocument()
    expect(
      within(list).getByRole('heading', { name: 'Roll for your next read' }),
    ).toBeInTheDocument()
    expect(
      within(list).getByRole('heading', { name: 'Read, rate, repeat' }),
    ).toBeInTheDocument()
  })

  it('states the shipped rating range and rating threshold, not a vague benefit', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    expect(howItWorks).toHaveTextContent(/rate it 0\.5[–-]5\.0/i)
    expect(howItWorks).toHaveTextContent(/4\.0 or higher/i)
  })

  it('describes continuity as a pool gate rather than claiming a crossover boost', () => {
    renderLanding()
    const differentiators = screen.getByRole('region', {
      name: "Why it's not just a tracker",
    })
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

  it('offers the live demo through the shared quiet action role', () => {
    renderLanding()
    const demo = screen.getByRole('link', { name: 'Try the live demo' })
    expect(demo).toHaveAttribute('href', '/demo')
    expect(demo).toHaveAttribute('data-landing-try-demo')
    expect(demo.className).toContain('action-quiet')
  })

  it('routes a first-time visitor to register and offers the hero sign-in path', () => {
    renderLanding()
    expect(screen.getByRole('link', { name: /create your queue/i })).toHaveAttribute(
      'href',
      '/register',
    )
    const signIn = screen.getByRole('link', { name: 'Sign in' })
    expect(signIn).toHaveAttribute('href', '/login')
    const hero = screen.getByRole('region', { name: 'Hero' })
    expect(within(hero).getByRole('link', { name: 'Sign in' })).toBe(signIn)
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

  it('keeps every text link on underline-hover with a focus-visible ring', () => {
    const { container } = renderLanding()
    expect(container.querySelectorAll('[class*="hover:opacity"]')).toHaveLength(0)
    for (const link of Array.from(container.querySelectorAll('a[href^="http"]'))) {
      expect(link.className).toContain('hover:underline')
      expect(link.className).toContain('focus-visible:ring-2')
    }
  })
})