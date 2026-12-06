import { render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReadingOrder } from '../services/api-reading-orders'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import type { ConnectedThreadInfo } from '../types'
import { ReadingRouteExplanation } from '../pages/RollPage/components/ReadingRouteExplanation'

// SAFETY: the route fixture supplies only the fields the timeline reads
const routes = [
  { id: 2, name: 'Secret Wars', completed_items: 2, total_items: 8 },
  { id: 1, name: 'Avengers path', completed_items: 5, total_items: 10 },
] as ReadingOrder[]
// SAFETY: the connection fixture supplies only the fields the explanation reads
const connections = [
  { thread_id: 9, dependency_id: 4, title: 'Prelude', connection_type: 'blocked_by' as const },
] as ConnectedThreadInfo[]

describe('ReadingRouteExplanation', () => {
  it('shows factual route context without a second readiness verdict', () => {
    render(
      <ReadingRouteExplanation
        isOpen
        issueId={7}
        issueLabel="Avengers #7"
        readingOrders={routes}
        connectedThreads={connections}
        onClose={vi.fn()}
      />,
    )

    expect(screen.getByRole('dialog', { name: 'Avengers #7' })).toBeVisible()
    expect(screen.getByText('Prelude')).toBeVisible()
    expect(screen.getByText('Avengers path')).toBeVisible()
    expect(screen.getByText('Secret Wars')).toBeVisible()
    expect(screen.getByText(/Roll already selected this issue/i)).toBeVisible()
    expect(screen.queryByText(/readiness/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/eligibility/i)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /retry/i })).not.toBeInTheDocument()
  })
})

describe('ReadingRouteExplanation canonical issue gate (#5905)', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

  function ownedCard(issueId: number): IssueCard {
    return {
      issue_id: issueId,
      thread_id: 9,
      thread_title: 'Avengers',
      issue_number: '7',
      status: 'unread',
      has_confirmed_identity: true,
      mapping_state: 'confirmed',
      rating: null,
      cover_image_url: null,
      comicvine_issue_id: null,
      read_at: null,
      issue_number_alias: null,
      display_issue_number: '7',
      provider_issue_number: null,
    }
  }

  function explanation(issueId: number | null) {
    return <ReadingRouteExplanation
      isOpen
      issueId={issueId}
      issueLabel="Avengers #7"
      readingOrders={routes}
      connectedThreads={connections}
      onClose={vi.fn()}
    />
  }

  beforeEach(() => {
    fetchCards.mockReset()
    fetchCards.mockResolvedValue([])
  })

  it('mounts a direct-read card only when the owner batch confirms the issue', async () => {
    fetchCards.mockResolvedValue([ownedCard(7)])

    render(explanation(7))

    expect(await screen.findByTestId('issue-card-trigger-7')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Read directly' })).toBeInTheDocument()
    expect(fetchCards).toHaveBeenCalledWith([7])
  })

  it('shows no card when the id is not canonical or the batch has no such issue', () => {
    render(explanation(0))
    expect(screen.queryByTestId('issue-card-trigger-0')).not.toBeInTheDocument()
    expect(fetchCards).not.toHaveBeenCalled()

    render(explanation(8))
    expect(screen.queryByTestId('issue-card-trigger-8')).not.toBeInTheDocument()
  })
})
