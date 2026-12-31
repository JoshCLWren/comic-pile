import { AxiosError } from 'axios'
import { affinityInsufficientHistory } from './affinityFixtures'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ManualRatingView } from '../pages/RollPage/components/ManualRatingView'
import { issueCardsApi, type IssueCard, type IssueReadRateResponse } from '../services/issueCardsApi'
import type { Issue } from '../types'
import api from '../services/api'
import type { IssueIdentityResponse } from '../services/api-comicvine'
import type { EffectiveTagsResponse } from '../services/api-tags'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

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

/** The unmapped issue has no ComicVine identity, metadata or tags yet. */
const identity: IssueIdentityResponse = {
  issue_id: 91,
  thread_id: 7,
  thread_title: 'Saga',
  has_confirmed_identity: false,
  comicvine_issue_id: null,
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}
const noTags: EffectiveTagsResponse = {
  target_type: 'issue',
  target_id: 91,
  direct_tags: [],
  effective_tags: [],
}

function setup(status: 'read' | 'unread' = 'unread') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  const onClose = vi.fn()
  const onBusy = vi.fn()
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ManualRatingView issue={{ ...issue, status }} card={{ ...card, status, rating: status === 'read' ? 4 : null }}
          threadTitle="Saga" currentDie={12} onClose={onClose} onBusy={onBusy} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
  return { onClose, onBusy }
}

beforeEach(() => {
  patch.mockReset()
  patch.mockResolvedValue(receipt)
  ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/issues/91/affinity': () => ({ data: affinityInsufficientHistory(91) }),
      // An owned issue with no ComicVine mapping answers null, not 404.
      'GET /api/v2/issues/91/comicvine': () => ({ data: null }),
      'GET /api/v2/comicvine/issues/91/identity': () => ({ data: identity }),
      'GET /api/v2/tags/effective/issues/91': () => ({ data: noTags }),
    },
  })
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('manual Rate workspace', () => {
  it('reuses the rating regions and cancels without writing', () => {
    const { onClose } = setup()
    expect(screen.getByTestId('rating-pillars-grid')).toBeVisible()
    expect(screen.getByTestId('rating-region-comic')).toHaveTextContent('Saga #3')
    // #8338: a manual save is a real rating, so the empty workspace promises no
    // die move and picking a value shows the same prediction a rolled result
    // shows (4.5 is at the default liked threshold: d12 steps down to d10).
    expect(screen.getByTestId('rating-region-decision')).toHaveTextContent('d12 → d12')
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.5' } })
    expect(screen.getByTestId('rating-region-decision')).toHaveTextContent('d12 → d10')
    expect(screen.queryByRole('button', { name: /roll again/i })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Back' }))
    expect(onClose).toHaveBeenCalledOnce()
    expect(patch).not.toHaveBeenCalled()
  })

  it('writes the exact unmapped issue once despite duplicate clicks', async () => {
    const { onClose } = setup()
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.5' } })
    const save = screen.getByRole('button', { name: 'Mark read and save' })
    fireEvent.click(save)
    fireEvent.click(save)
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce())
    expect(patch).toHaveBeenCalledExactlyOnceWith(91, expect.objectContaining({ status: 'read', rating: 4.5 }))
  })

  it('starts an unrated issue empty and keeps Save disabled until a value is picked', () => {
    setup()

    expect(screen.getByText('–')).toBeInTheDocument()
    expect(screen.getByTestId('rating-empty-prompt')).toBeInTheDocument()
    const save = screen.getByRole('button', { name: 'Mark read and save' })
    expect(save).toBeDisabled()
    fireEvent.click(save)
    expect(patch).not.toHaveBeenCalled()

    fireEvent.change(screen.getByRole('slider'), { target: { value: '3.5' } })

    expect(save).toBeEnabled()
  })

  it('retries the exact failed direct intent with the original idempotency key', async () => {
    patch.mockRejectedValueOnce(new AxiosError('timeout of 10000ms exceeded', 'ECONNABORTED'))
    const { onClose } = setup()
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.5' } })
    fireEvent.click(screen.getByRole('button', { name: 'Mark read and save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(/couldn.t confirm.*save again/i)
    expect(onClose).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Mark read and save' }))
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
