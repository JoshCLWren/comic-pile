import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import {
  commitResult,
  globalSource,
  previewResponse,
  serverReplacementPreview,
} from './fixtures/customCblReplacementSources'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const PREVIEW = 'POST /api/v2/reading-lists/9/replacements:preview'
const COMMIT = 'POST /api/v2/reading-lists/9/replacements'
const UPDATE = 'PUT /api/v2/reading-lists/9'

/** Source that adopts only the first saved comic, leaving the second as a manual extra. */
async function openReview() {
  const entry = existingList.entries[0]!
  transport.handlers['GET /api/v2/cblSources'] = () => ({ data: { items: [globalSource] } })
  transport.handlers[`GET /api/v2/cblSources/${globalSource.id}/adoptionPreview`] = () => ({ data:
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
  })
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder /></MemoryRouter>
    </QueryClientProvider>,
  )
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom list' }))
  fireEvent.change(await screen.findByLabelText('Custom list'), { target: { value: '9' } })
  await screen.findByText('Starman #55')
  fireEvent.click(screen.getByRole('button', { name: 'Replace using a shared reading list' }))
  fireEvent.change(screen.getByLabelText('Search shared reading lists'), { target: { value: 'Starman' } })
  fireEvent.click(screen.getByRole('button', { name: 'Find reading lists' }))
  fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
  await screen.findByTestId('confirm-replace')
}

function guardError(code: string) {
  return { status: 409, data: { detail: { code, message: code } } }
}

/** Replacement commit bodies the editor sent, in order. */
function commits() {
  return transport.calls(COMMIT).map(request => jsonBody<{ issue_ids: number[]; confirm_manual_removals?: boolean; idempotency_key: string }>(request))
}

describe('CustomCBLBuilder transactional replacement guards', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
      'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
      // The builder reads the saved reader projection for position/eligibility (#6737).
      'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
      'GET /api/v2/reading-lists/issue-candidates': () => ({ data: [] }),
      'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
      [PREVIEW]: () => ({ data: serverReplacementPreview }),
      [COMMIT]: () => ({ data: commitResult }),
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
    vi.restoreAllMocks()
  })

  it('previews the exact list and chosen source through the v2 endpoint', async () => {
    await openReview()
    expect(transport.calls(PREVIEW).map(request => jsonBody<{ source_list_id: number }>(request))).toContainEqual(
      expect.objectContaining({ source_list_id: globalSource.id }),
    )
  })

  it('keeps saved manual extras by default and sends consent only after the explicit opt-out', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('toggle-30001'))
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()
    fireEvent.click(screen.getByTestId('confirm-manual-removal'))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(commits()).toHaveLength(1))
    expect(commits()[0]).toEqual(expect.objectContaining({
      issue_ids: [26360],
      confirm_manual_removals: true,
    }))
  })

  it('shows busy feedback and preserves choices through a failed replacement before retrying the same save', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('toggle-30001'))
    expect(screen.getByTestId('confirm-replace')).toBeDisabled()
    fireEvent.click(screen.getByTestId('confirm-manual-removal'))
    expect(screen.getByTestId('confirm-replace')).not.toBeDisabled()

    let rejectCommit: (reason?: unknown) => void = () => {}
    transport.handlers[COMMIT] = () => new Promise((_resolve, reject) => {
      rejectCommit = reject
    })
    fireEvent.click(screen.getByTestId('confirm-replace'))
    const confirm = screen.getByTestId('confirm-replace')
    await waitFor(() => expect(confirm).toHaveTextContent('Replacing Reading List…'))
    expect(confirm).toBeDisabled()
    expect(confirm).toHaveAttribute('aria-busy', 'true')
    expect(screen.getByTestId('cbl-replace-review')).toHaveAttribute('aria-busy', 'true')
    expect(screen.getByTestId('cancel-replace')).toBeDisabled()
    expect(screen.getByTestId('toggle-30001')).toBeDisabled()

    transport.handlers[COMMIT] = () => ({ data: commitResult })
    await act(async () => {
      rejectCommit(new Error('Connection lost'))
    })
    expect(await screen.findByRole('alert')).toHaveTextContent('Connection lost')
    expect(screen.getByTestId('cbl-replace-error')).toHaveTextContent(
      'Your choices are still here. Confirm replacement again to retry the same save.',
    )
    expect(screen.getByTestId('toggle-30001')).not.toBeChecked()
    expect(screen.getByTestId('confirm-manual-removal')).toBeChecked()
    expect(screen.getByTestId('confirm-replace')).not.toBeDisabled()

    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    const [first, second] = commits()
    expect(first).toEqual(expect.objectContaining({
      issue_ids: [26360],
      confirm_manual_removals: true,
    }))
    expect(second).toEqual(first)
  })

  it('reuses one idempotency key when the same reviewed commit is retried after a failure', async () => {
    await openReview()
    transport.handlers[COMMIT] = () => {
      // The first attempt fails in transit; the retry reaches the server.
      transport.handlers[COMMIT] = () => ({ data: commitResult })
      return Promise.reject(new Error('Connection lost'))
    }
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Connection lost')
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    const [first, second] = commits()
    expect(first!.idempotency_key).toBe(second!.idempotency_key)
  })

  it.each([
    ['cbl_source_revision_stale', 'shared reading list changed'],
    ['manual_entry_removal_requires_confirmation', 'manual comics would be dropped'],
  ])('shows the %s rejection and writes nothing', async (code, text) => {
    await openReview()
    transport.handlers[COMMIT] = () => guardError(code)
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent(text)
    expect(transport.calls(UPDATE)).toHaveLength(0)
    expect(screen.getByTestId('cbl-replace-review')).toBeInTheDocument()
  })

  it('cancel closes the review with no write of any kind', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('cancel-replace'))
    expect(screen.queryByTestId('cbl-replace-review')).not.toBeInTheDocument()
    expect(transport.calls(COMMIT)).toHaveLength(0)
    expect(transport.calls(UPDATE)).toHaveLength(0)
  })

  it('never falls back to the generic list update for a replacement commit', async () => {
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    expect(transport.calls(COMMIT)).toHaveLength(1)
    expect(transport.calls(UPDATE)).toHaveLength(0)
  })
})
