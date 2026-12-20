/**
 * Shared card contract for the exact-issue missing-cover repair (#6203).
 *
 * The card derives "cover missing" only from a confirmed identity plus an
 * absent persisted cover. Unknown cover state never offers a repair.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ComicIssueCard } from '../components/ComicIssueCard'
import api from '../services/api'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

// The real mapping action renders; the card supplies the identity, so opening
// a card sends no request. The ledger proves that and keeps it off the network.
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

beforeEach(() => {
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

function expectRepairOffered() {
  expect(
    screen.getByRole('button', { name: 'Refresh ComicVine cover and details for issue #Annual 1' }),
  ).toBeVisible()
}

function expectNoRepair() {
  expect(screen.getByTestId('comic-mapping-action')).toBeInTheDocument()
  expect(screen.queryByTestId('comic-mapping-cover-repair')).not.toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Refresh ComicVine cover/ })).not.toBeInTheDocument()
}

const card: IssueCard = {
  issue_id: 75,
  thread_id: 8,
  thread_title: 'Cable',
  issue_number: 'Annual 1',
  status: 'read',
  rating: 4,
  mapping_state: 'unmapped',
  has_confirmed_identity: false,
}

function wrapper({ children }: { children: React.ReactNode }) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

function renderCard(
  overrides: Partial<IssueCard>,
  status: 'read' | 'unread' = 'read',
) {
  return render(
    <ComicIssueCard
      issueId={75}
      card={{ ...card, status, ...overrides }}
      threadTitle="Cable"
      issueNumber="Annual 1"
      status={status}
      variant="compact"
    />,
    { wrapper },
  )
}

describe('ComicIssueCard cover repair scope (#6203)', () => {
  it('offers repair for an unread non-frontier issue in a substantially read series', () => {
    const patchIssueSpy = vi.spyOn(issueCardsApi, 'patchIssue')
    renderCard(
      {
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: '987',
        cover_image_url: null,
      },
      'unread',
    )
    expectRepairOffered()
    // Exactly the same exact-identity repair is offered without reading or rating.
    expect(patchIssueSpy).not.toHaveBeenCalled()
    patchIssueSpy.mockRestore()
  })

  it('offers repair for an already-read issue without triggering a read/rating write', () => {
    const patchIssueSpy = vi.spyOn(issueCardsApi, 'patchIssue')
    renderCard(
      {
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: '987',
        cover_image_url: null,
      },
      'read',
    )
    expectRepairOffered()
    expect(patchIssueSpy).not.toHaveBeenCalled()
    patchIssueSpy.mockRestore()
  })

  it('offers repair for a confirmed issue with no persisted cover', () => {
    renderCard({
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '987',
      cover_image_url: null,
    })
    expectRepairOffered()
  })

  it('does not offer repair when the confirmed cover is present', () => {
    renderCard({
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '987',
      cover_image_url: 'https://comicvine.gamespot.com/cable-annual-1.jpg',
    })
    expectNoRepair()
  })

  it('does not offer repair for an unmapped issue or unknown cover state', () => {
    renderCard({ mapping_state: 'unmapped', has_confirmed_identity: false })
    expectNoRepair()
  })

  it('leaves cover state unknown when there is no card projection', () => {
    render(
      <ComicIssueCard
        issueId={75}
        threadTitle="Cable"
        issueNumber="Annual 1"
        status="read"
        variant="compact"
      />,
      { wrapper },
    )
    expectNoRepair()
  })
})
