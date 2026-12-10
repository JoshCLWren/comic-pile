import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { beforeEach, expect, it, vi } from 'vitest'
import { ComicIssueCard } from '../components/ComicIssueCard'
import { issueCardsApi, type IssueCard, type IssueReadRateResponse } from '../services/issueCardsApi'

// The mapping surface is not rendered by these saves; stubbing it keeps the
// test focused on the onSaved seam instead of provider-intelligence wiring.
vi.mock('../components/ComicIssueMappingAction', () => ({ default: () => null }))

const card: IssueCard = {
  issue_id: 75, thread_id: 8, thread_title: 'Cable', issue_number: 'Annual 1', status: 'read',
  rating: 4, mapping_state: 'unmapped', has_confirmed_identity: false,
}
const receipt: IssueReadRateResponse = {
  issue: card, thread: { thread_id: 8, issues_remaining: 1, status: 'active' },
  read_event_created: false, rating_event_created: true, replayed: false,
}
const patch = vi.spyOn(issueCardsApi, 'patchIssue')

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

function mount(onSaved: (issueId: number) => void) {
  render(
    <ComicIssueCard
      issueId={75}
      card={{ ...card, status: 'unread' }}
      threadTitle="Fallback"
      issueNumber="1"
      status="unread"
      showMapping={false}
      onSaved={onSaved}
    />,
    { wrapper },
  )
}

beforeEach(() => { patch.mockReset(); patch.mockResolvedValue(receipt) })

it('clears the browser-owned pending selection only after a successful read-now save (#6494)', async () => {
  const onSaved = vi.fn()
  mount(onSaved)
  expect(onSaved).not.toHaveBeenCalled()
  await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
  await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledExactlyOnceWith(75))
  expect(screen.queryByTestId('comic-issue-rating-editor')).not.toBeInTheDocument()
})

it('keeps the pending selection when a read-now save fails (#6494)', async () => {
  patch.mockRejectedValueOnce(new Error('offline'))
  const onSaved = vi.fn()
  mount(onSaved)
  await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
  await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
  await screen.findByRole('alert')
  expect(onSaved).not.toHaveBeenCalled()
})
