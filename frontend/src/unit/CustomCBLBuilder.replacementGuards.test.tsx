import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import {
  commitResult,
  globalSource,
  previewResponse,
  serverReplacementPreview,
} from './fixtures/customCblReplacementSources'

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  update: vi.fn(),
  searchIssues: vi.fn(),
  replacementPreview: vi.fn(),
  replacementCommit: vi.fn(),
}))
vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return { ...actual, customCBLApi: mocks }
})
const cblMocks = vi.hoisted(() => ({ discover: vi.fn(), preview: vi.fn() }))
vi.mock('../services/api-cbl-sources', async () => {
  const actual = await vi.importActual<typeof import('../services/api-cbl-sources')>(
    '../services/api-cbl-sources',
  )
  return { ...actual, cblSourcesApi: cblMocks }
})

/** Source that adopts only the first saved comic, leaving the second as a manual extra. */
async function openReview() {
  const entry = existingList.entries[0]!
  cblMocks.discover.mockResolvedValue([globalSource])
  cblMocks.preview.mockResolvedValue(
    previewResponse([
      {
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: entry.series_name,
        issue_number: entry.issue_number,
        series_group_id: String(entry.thread_id),
        adoption_class: 'existing',
        adoption_decision: 'included_existing',
        adopted: true,
        resolved_issue_id: entry.issue_id,
        resolution_status: 'resolved_exact',
      },
    ]),
  )
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
  await screen.findByText('Starman #55')
  fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
  fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
  fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
  fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
  await screen.findByTestId('confirm-replace')
}

function guardError(code: string) {
  return {
    isAxiosError: true,
    response: { status: 409, data: { detail: { code, message: code } } },
  }
}

describe('CustomCBLBuilder transactional replacement guards', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    mocks.list.mockResolvedValue([
      { id: 9, name: existingList.name, description: existingList.description,
        mode: existingList.mode, issue_count: 2, updated_at: existingList.updated_at },
    ])
    mocks.get.mockResolvedValue(existingList)
    mocks.searchIssues.mockResolvedValue([])
    mocks.replacementPreview.mockResolvedValue(serverReplacementPreview)
    mocks.replacementCommit.mockResolvedValue(commitResult)
  })

  it('previews the exact list and chosen source through the v2 endpoint', async () => {
    await openReview()
    expect(mocks.replacementPreview).toHaveBeenCalledWith(9, expect.objectContaining({
      source_list_id: globalSource.id,
    }))
  })

  it('keeps saved manual extras by default and sends consent only after the explicit opt-out', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('toggle-30001'))
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()
    fireEvent.click(screen.getByTestId('confirm-manual-removal'))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.replacementCommit).toHaveBeenCalledTimes(1))
    expect(mocks.replacementCommit).toHaveBeenCalledWith(9, expect.objectContaining({
      issue_ids: [26360],
      confirm_manual_removals: true,
    }))
  })

  it('reuses one idempotency key when the same reviewed commit is retried after a failure', async () => {
    await openReview()
    mocks.replacementCommit.mockRejectedValueOnce(new Error('Connection lost'))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Connection lost')
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    const [first, second] = mocks.replacementCommit.mock.calls.map((call) => call[1])
    expect(first.idempotency_key).toBe(second.idempotency_key)
  })

  it.each([
    ['cbl_source_revision_stale', 'CBL source changed'],
    ['manual_entry_removal_requires_confirmation', 'manual comics would be dropped'],
  ])('shows the %s rejection and writes nothing', async (code, text) => {
    await openReview()
    mocks.replacementCommit.mockRejectedValueOnce(guardError(code))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent(text)
    expect(mocks.update).not.toHaveBeenCalled()
    expect(screen.getByTestId('cbl-replace-review')).toBeInTheDocument()
  })

  it('cancel closes the review with no write of any kind', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('cancel-replace'))
    expect(screen.queryByTestId('cbl-replace-review')).not.toBeInTheDocument()
    expect(mocks.replacementCommit).not.toHaveBeenCalled()
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('never falls back to the generic list update for a replacement commit', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    expect(mocks.replacementCommit).toHaveBeenCalledTimes(1)
    expect(mocks.update).not.toHaveBeenCalled()
  })
})
