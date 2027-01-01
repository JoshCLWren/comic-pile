import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { ComicIssueCard } from '../components/ComicIssueCard'
import api from '../services/api'
import type { IssueCard } from '../services/issueCardsApi'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

// The real mapping action renders here. The card supplies the identity, so it
// sends no request; the ledger proves that and keeps the test off the network.
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

beforeEach(() => {
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

const baseCard: IssueCard = {
  issue_id: 75,
  thread_id: 8,
  thread_title: 'Generation X',
  issue_number: '46',
  status: 'unread',
  rating: null,
  mapping_state: 'confirmed',
  has_confirmed_identity: true,
  comicvine_issue_id: '83111',
  provider_issue_number: '18',
}

function wrapper({ children }: { children: React.ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

function renderMappedCard(overrides: Partial<IssueCard> = {}, showMapping = false) {
  render(
    <ComicIssueCard
      issueId={75}
      card={{ ...baseCard, ...overrides }}
      threadTitle="Generation X"
      issueNumber="46"
      status="unread"
      showMapping={showMapping}
    />,
    { wrapper },
  )
}

describe('reader-facing card rating header provider label (#6193)', () => {
  it('omits the provider number from the inline rating header while keeping ComicVine identity and rating controls', async () => {
    renderMappedCard()
    expect(screen.getByRole('article', { name: 'Issue Generation X #46' })).toBeVisible()
    const identity = screen.getByTestId('comic-issue-provider-identity')
    expect(identity).toHaveTextContent('View on ComicVine')
    expect(identity).not.toHaveTextContent(/#83111|83111/)
    expect(screen.getByRole('link', { name: 'View on ComicVine' })).toHaveAttribute(
      'href',
      'https://comicvine.gamespot.com/issue/4000-83111/',
    )
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText(/Provider #18/)).not.toBeInTheDocument()
    expect(screen.queryByText(/provider issue #18/i)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Read now' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Rate / Mark read' })).toBeEnabled()

    await userEvent.click(screen.getByRole('button', { name: 'Rate / Mark read' }))
    expect(screen.getByTestId('comic-issue-rating-editor')).toBeVisible()
    expect(screen.getByRole('slider')).toBeVisible()
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText(/provider issue #18/i)).not.toBeInTheDocument()
  })

  it('omits the provider label when provider and authored numbers match, with no empty placeholder', () => {
    renderMappedCard({
      thread_title: 'Spawn/WildC.A.T.S.',
      issue_number: '3',
      comicvine_issue_id: '129660',
      provider_issue_number: '3',
    })
    expect(screen.getByRole('article', { name: 'Issue Spawn/WildC.A.T.S. #3' })).toBeVisible()
    const identity = screen.getByTestId('comic-issue-provider-identity')
    expect(identity).toHaveTextContent('View on ComicVine')
    expect(identity).not.toHaveTextContent(/129660/)
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText(/provider issue/i)).not.toBeInTheDocument()
  })

  it('keeps the provider number available to mapping and correction while hiding it from the header', () => {
    renderMappedCard({}, true)
    // The mapping controls still name the provider number for correction.
    expect(
      screen.getByRole('button', { name: 'Change ComicVine match for issue #46 [CV #18]' }),
    ).toBeVisible()
    const identity = screen.getByTestId('comic-issue-provider-identity')
    expect(identity).toHaveTextContent('View on ComicVine')
    expect(identity).not.toHaveTextContent(/83111/)
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText(/provider issue/i)).not.toBeInTheDocument()
  })

  it('keeps an unmapped card map action free of provider-number text', () => {
    renderMappedCard(
      { has_confirmed_identity: false, mapping_state: 'unmapped', comicvine_issue_id: null, provider_issue_number: null },
      true,
    )
    expect(screen.getByRole('button', { name: 'Match issue #46 to ComicVine' })).toBeVisible()
    expect(screen.queryByTestId('comic-issue-provider-identity')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText(/provider issue/i)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Read now' })).toBeEnabled()
  })
})
