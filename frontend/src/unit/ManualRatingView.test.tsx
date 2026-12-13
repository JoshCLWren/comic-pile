import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ManualRatingView } from '../pages/RollPage/components/ManualRatingView'
import { issueCardsApi, type IssueCard, type IssueReadRateResponse } from '../services/issueCardsApi'
import type { Issue } from '../types'
import type { RatingThread } from '../pages/RollPage/types'

vi.mock('../pages/RollPage/components/ComicPillar', () => ({
  ComicPillar: ({ activeRatingThread }: { activeRatingThread: RatingThread }) =>
    <h2>{activeRatingThread.title} #{activeRatingThread.issue_number}</h2>,
}))
vi.mock('../pages/RollPage/components/OptionalReadingCards', () => ({
  OptionalReadingCards: () => <div>Reading context</div>,
}))

const issue: Issue = {
  id: 91, thread_id: 7, issue_number: '3', status: 'unread', position: 3,
  created_at: '2026-11-24T00:00:00Z', read_at: null,
}
const card: IssueCard = {
  issue_id: 91, thread_id: 7, thread_title: 'Saga', issue_number: '3',
  status: 'unread', rating: null, mapping_state: 'unmapped', has_confirmed_identity: false,
}
const receipt: IssueReadRateResponse = {
  issue: { ...card, status: 'read', rating: 4.5 },
  thread: { thread_id: 7, issues_remaining: 2, status: 'active' },
  read_event_created: true, rating_event_created: true, replayed: false,
}
const patch = vi.spyOn(issueCardsApi, 'patchIssue')

function setup(status: 'read' | 'unread' = 'unread') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  const onClose = vi.fn()
  const onBusy = vi.fn()
  render(
    <QueryClientProvider client={client}>
      <ManualRatingView issue={{ ...issue, status }} card={{ ...card, status, rating: status === 'read' ? 4 : null }}
        threadTitle="Saga" currentDie={12} onClose={onClose} onBusy={onBusy} />
    </QueryClientProvider>,
  )
  return { onClose, onBusy }
}

beforeEach(() => { patch.mockReset(); patch.mockResolvedValue(receipt) })

describe('manual Rate workspace', () => {
  it('reuses the rating regions and cancels without writing', () => {
    const { onClose } = setup()
    expect(screen.getByTestId('rating-pillars-grid')).toBeVisible()
    expect(screen.getByTestId('rating-region-comic')).toHaveTextContent('Saga #3')
    expect(screen.getByTestId('rating-region-decision')).toHaveTextContent('d12 stays unchanged')
    expect(screen.queryByRole('button', { name: 'Roll again' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel reading' }))
    expect(onClose).toHaveBeenCalledOnce()
    expect(patch).not.toHaveBeenCalled()
  })

  it('writes the exact unmapped issue once despite duplicate clicks', async () => {
    const { onClose } = setup()
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.5' } })
    const save = screen.getByRole('button', { name: 'Mark read & save' })
    fireEvent.click(save)
    fireEvent.click(save)
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce())
    expect(patch).toHaveBeenCalledExactlyOnceWith(91, expect.objectContaining({ status: 'read', rating: 4.5 }))
  })

  it('retries the exact failed direct intent with the original idempotency key', async () => {
    patch.mockRejectedValueOnce(new Error('save offline'))
    const { onClose } = setup()
    fireEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('save offline')
    expect(onClose).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce())
    expect(patch).toHaveBeenCalledTimes(2)
    expect(patch.mock.calls[1]).toEqual(patch.mock.calls[0])
  })

  it('edits a read issue using its saved rating without another read event', async () => {
    const { onClose } = setup('read')
    expect(screen.getByRole('slider')).toHaveValue('4')
    fireEvent.click(screen.getByRole('button', { name: 'Save rating' }))
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce())
    expect(patch).toHaveBeenCalledExactlyOnceWith(91, expect.objectContaining({ status: undefined, rating: 4 }))
  })
})
