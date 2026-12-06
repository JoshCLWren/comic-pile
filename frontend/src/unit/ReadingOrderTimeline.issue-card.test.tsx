import { render, screen } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactElement } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingOrderTimeline from '../components/ReadingOrderTimeline'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

function renderTimeline(node: ReactElement) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={client}>{node}</QueryClientProvider>)
}

const thread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 5,
  total_issues: 12,
  next_unread_issue_number: '2',
  next_unread_issue_id: 101,
}

function ownedCard(issueId: number): IssueCard {
  return {
    issue_id: issueId,
    thread_id: 2,
    thread_title: 'Earlier Series',
    issue_number: '2',
    status: 'unread',
    has_confirmed_identity: true,
    mapping_state: 'confirmed',
    rating: null,
    cover_image_url: 'https://images.test/cover.jpg',
    comicvine_issue_id: '4000-2',
    read_at: null,
    issue_number_alias: null,
    display_issue_number: '2',
    provider_issue_number: null,
  }
}

function timeline(targetIssueId: number) {
  const dependencies = [{
    id: 1,
    source_thread_id: 2,
    target_thread_id: null,
    source_issue_id: 1,
    target_issue_id: targetIssueId,
    source_label: 'Source #1',
    target_label: targetIssueId > 0 ? 'Target #2' : 'Unresolved gate',
    target_issue_thread_id: 1,
    source_issue_thread_id: 2,
    is_issue_level: true,
    created_at: 'now',
  }]
  return <ReadingOrderTimeline
    // SAFETY: the fixtures supply only the fields the timeline reads
    thread={thread as never}
    dependencies={dependencies as never}
  />
}

describe('ReadingOrderTimeline shared issue card', () => {
  beforeEach(() => {
    fetchCards.mockReset()
    fetchCards.mockResolvedValue([])
  })

  it('mounts the shared card with owner-scoped identity for a canonical gate', async () => {
    fetchCards.mockResolvedValue([ownedCard(101)])

    renderTimeline(timeline(101))

    expect(await screen.findByText('Earlier Series #2')).toBeInTheDocument()
    const trigger = screen.getByTestId('issue-card-trigger-101')
    expect(trigger).toHaveTextContent('Read directly')
    expect(fetchCards).toHaveBeenCalledWith([101])
  })

  it('keeps the direct-read card when the batch has no cover or metadata', () => {
    renderTimeline(timeline(101))

    const trigger = screen.getByTestId('issue-card-trigger-101')
    expect(trigger).toHaveTextContent('Target #2')
    expect(trigger).toHaveTextContent('Read directly')
  })

  it('shows a plain reference without a card or request for a non-canonical gate', () => {
    renderTimeline(timeline(0))

    expect(screen.queryByTestId('issue-card-trigger-0')).not.toBeInTheDocument()
    expect(screen.getByText('Unresolved gate')).toBeInTheDocument()
    expect(fetchCards).not.toHaveBeenCalled()
  })
})
