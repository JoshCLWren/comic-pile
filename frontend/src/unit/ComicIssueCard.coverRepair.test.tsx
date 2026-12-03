/**
 * Shared card contract for the exact-issue missing-cover repair (#6203).
 *
 * The card derives "cover missing" only from a confirmed identity plus an
 * absent persisted cover. Unknown cover state never offers a repair.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ComicIssueCard } from '../components/ComicIssueCard'
import type { IssueCard } from '../services/issueCardsApi'

vi.mock('../components/ComicIssueMappingAction', () => ({
  default: ({ coverMissing }: { coverMissing?: boolean }) => (
    <span
      data-testid="mapping-action"
      data-cover-missing={coverMissing === undefined ? 'unknown' : String(coverMissing)}
    />
  ),
}))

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

function renderCard(overrides: Partial<IssueCard>) {
  return render(
    <ComicIssueCard
      issueId={75}
      card={{ ...card, ...overrides }}
      threadTitle="Cable"
      issueNumber="Annual 1"
      status="read"
      variant="compact"
    />,
    { wrapper },
  )
}

describe('ComicIssueCard cover repair scope (#6203)', () => {
  it('offers repair for a confirmed issue with no persisted cover', () => {
    renderCard({
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '987',
      cover_image_url: null,
    })
    expect(screen.getByTestId('mapping-action')).toHaveAttribute('data-cover-missing', 'true')
  })

  it('offers the same exact repair for an unread non-frontier issue in a heavily read series', () => {
    renderCard({
      issue_id: 1668,
      thread_id: 12,
      thread_title: 'X-Men Vol. 2',
      issue_number: '96',
      status: 'unread',
      rating: null,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '4605',
      cover_image_url: null,
    })
    expect(screen.getByTestId('mapping-action')).toHaveAttribute('data-cover-missing', 'true')
  })

  it('offers the same exact repair for an already-read issue', () => {
    renderCard({
      status: 'read',
      rating: 4,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '987',
      cover_image_url: null,
    })
    expect(screen.getByTestId('mapping-action')).toHaveAttribute('data-cover-missing', 'true')
  })

  it('shows the persisted confirmed cover after reload and does not offer repair', () => {
    renderCard({
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '987',
      cover_image_url: 'https://comicvine.gamespot.com/cable-annual-1.jpg',
    })
    expect(screen.getByTestId('mapping-action')).toHaveAttribute('data-cover-missing', 'false')
  })

  it('does not offer repair for an unmapped issue or unknown cover state', () => {
    renderCard({ mapping_state: 'unmapped', has_confirmed_identity: false })
    expect(screen.getByTestId('mapping-action')).toHaveAttribute('data-cover-missing', 'false')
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
    expect(screen.getByTestId('mapping-action')).toHaveAttribute('data-cover-missing', 'unknown')
  })
})
