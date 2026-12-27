import { render, screen, within } from '../test/renderWithQueryClient'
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

describe('LandingPage', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('leads with a single verb-led H1', () => {
    renderLanding()
    expect(
      screen.getByRole('heading', {
        level: 1,
        name: 'Let the dice pick your next read.',
      }),
    ).toBeInTheDocument()
    expect(screen.queryByText('Cover-first reading')).not.toBeInTheDocument()
  })

  it('keeps the demo action and primary signup action in the hero', () => {
    renderLanding()
    const demoLink = screen.getByRole('link', { name: 'Try the live demo' })
    expect(demoLink).toHaveAttribute('href', '/demo')
    expect(demoLink).toHaveAttribute('data-landing-try-demo')

    expect(screen.getByRole('link', { name: /create your library/i })).toHaveAttribute(
      'href',
      '/register',
    )
    expect(screen.queryByRole('heading', { name: 'Start your stack' })).not.toBeInTheDocument()
  })

  it('explains the roll as a single ordered list', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    const list = within(howItWorks).getByRole('list')
    expect(list.tagName).toBe('OL')
    expect(within(list).getAllByRole('listitem')).toHaveLength(3)
    expect(howItWorks).toHaveTextContent(/build your library/i)
    expect(howItWorks).toHaveTextContent(/roll for your next read/i)
    expect(howItWorks).toHaveTextContent(/read, rate, repeat/i)
  })

  it('states the shipped rating range and threshold', () => {
    renderLanding()
    const howItWorks = screen.getByRole('region', { name: 'How the roll works' })
    expect(howItWorks).toHaveTextContent(/rate it 0\.5[–-]5\.0/i)
    expect(howItWorks).toHaveTextContent(/4\.0 or higher/i)
  })

  it('describes continuity as a pool gate rather than a boost', () => {
    renderLanding()
    const differentiators = screen.getByRole('region', { name: "Why it's not just a tracker" })
    expect(differentiators).toHaveTextContent(/held out of the pool/i)
    expect(differentiators).not.toHaveTextContent(/get a boost/i)
  })

  it('routes a first-time visitor to sign in without a second CTA panel', () => {
    renderLanding()
    expect(screen.getByText(/already have an account\?/i)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/login')
  })

  it('greets a returning visitor without changing auth routes', () => {
    markReturningVisitor()
    renderLanding()
    expect(screen.getByText('Welcome back')).toBeInTheDocument()
    expect(screen.queryByText(/already have an account\?/i)).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/login')
    expect(screen.getByRole('link', { name: /create your library/i })).toHaveAttribute(
      'href',
      '/register',
    )
  })

  it('keeps a single source link and removes generic marketing phrases', () => {
    renderLanding()
    const sourceLinks = screen.getAllByRole('link', { name: /source on github/i })
    expect(sourceLinks).toHaveLength(1)
    expect(sourceLinks[0]).toHaveAttribute('href', 'https://github.com/JoshCLWren/comic-pile')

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
})
