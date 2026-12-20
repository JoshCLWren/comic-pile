/**
 * Issue #6924: every save outcome is reachable from the persistent Reading
 * List save bar, beside the control that triggered it, instead of at the
 * bottom of a long editor.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import type { ReadingListPredecessorChange } from '../services/api-custom-cbl'
import { issueCardsApi } from '../services/issueCardsApi'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

const PUT = 'PUT /api/v2/reading-lists/9'
const DETAIL = 'GET /api/v2/reading-lists/9'
const SAVED = { ...existingList, updated_at: '2026-09-14T05:00:00Z' }
let transport: ReadingListTransport
let putAnswers: LedgerResponse[]

const CHANGE: ReadingListPredecessorChange = {
  issue_id: 30001,
  issue_name: 'All-Star Comics #1',
  before_issue_ids: [26360],
  before_issue_names: ['Starman #55'],
  after_issue_ids: [],
  after_issue_names: [],
}

function renderEditor() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder initialListId={9} lockListSelection /></MemoryRouter>
    </QueryClientProvider>,
  )
}

/** Open the editor, make one edit and press the bar's Save. */
async function editAndSave() {
  renderEditor()
  await screen.findByText('Starman #55')
  const bar = await screen.findByTestId('reading-list-save-bar')
  fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
  fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
  return bar
}

/** The draft is still the reader's edit, not the saved list. */
function expectDraftKept(bar: HTMLElement) {
  expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()
  expect(within(bar).getByRole('button', { name: 'Discard changes' })).toBeEnabled()
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  putAnswers = []
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
    [DETAIL]: () => ({ data: existingList }),
    'GET /api/v2/reading-lists/9/reader': () => ({
      data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: 'available', explanation: null })) },
    }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
    [PUT]: () => putAnswers.shift() ?? { data: SAVED },
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Reading List save bar feedback (#6924)', () => {
  it('shows a reading cycle in the bar and keeps the draft', async () => {
    putAnswers = [{
      status: 422,
      data: { detail: {
        code: 'reading_list_cycle',
        message: 'Reading constraint cycle: Issue 26360 -> Issue 30001',
        path: [{
          source_issue_id: 26360, source_issue_name: 'Starman #55', source_thread_id: 180,
          target_issue_id: 30001, target_issue_name: 'All-Star Comics #1', target_thread_id: 9001,
          origin: 'list JSA strict order', prerequisite_origin: null, provenance: [],
        }],
      } },
    }]
    const bar = await editAndSave()

    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('Starman #55 → All-Star Comics #1')
    expect(alert).toHaveTextContent('Conflicting requirements: list JSA strict order')
    expect(alert).toHaveTextContent('discard the draft to keep the saved order')
    expect(alert).not.toHaveTextContent('26360')
    expect(within(bar).getByText('Save failed')).toBeInTheDocument()
    expect(screen.getAllByRole('alert')).toHaveLength(1)
    expect(within(bar).queryByText('Changes saved')).not.toBeInTheDocument()
    expectDraftKept(bar)
    fireEvent.click(within(bar).getByRole('button', { name: 'Discard changes' }))
    await waitFor(() => expect(screen.getByLabelText('Skip Starman series in this list')).not.toBeChecked())
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('offers Refresh latest list from the bar after a stale write, and only reloads on request', async () => {
    putAnswers = [{ status: 409, data: { detail: { code: 'reading_list_stale_write', message: 'Reading list changed' } } }]
    const bar = await editAndSave()

    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('Reading list changed')
    expect(screen.getAllByRole('button', { name: 'Refresh latest list' })).toHaveLength(1)
    expectDraftKept(bar)
    const detailReads = transport.calls(DETAIL).length

    fireEvent.click(within(alert).getByRole('button', { name: 'Refresh latest list' }))
    await waitFor(() => expect(within(bar).queryByRole('alert')).not.toBeInTheDocument())
    expect(transport.calls(DETAIL).length).toBe(detailReads + 1)
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('shows a transport failure in the bar instead of at the foot of the editor', async () => {
    putAnswers = [{ status: 500, data: { detail: 'Reading List storage is unavailable' } }]
    const bar = await editAndSave()

    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('Reading List storage is unavailable')
    expect(screen.getAllByRole('alert')).toHaveLength(1)
    expect(within(bar).getByText('Save failed')).toBeInTheDocument()
    expectDraftKept(bar)
  })

  it('holds the save at a confirming state and sends the server payload unchanged', async () => {
    putAnswers = [{ status: 409, data: { detail: { code: 'reading_list_predecessor_confirmation_required', predecessor_changes: [CHANGE] } } }]
    const bar = await editAndSave()

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(within(bar).getByText('Confirm the waiting changes to save')).toBeInTheDocument()
    expect(within(bar).queryByRole('alert')).not.toBeInTheDocument()
    expect(within(bar).queryByText('Changes saved')).not.toBeInTheDocument()

    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm and save' }))
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    const puts = transport.calls(PUT)
    expect(puts).toHaveLength(2)
    expect(jsonBody<{ confirmed_predecessor_changes?: ReadingListPredecessorChange[] }>(puts[1]).confirmed_predecessor_changes).toEqual([CHANGE])
  })

  it('keeps the draft unsaved when the reader cancels the confirmation', async () => {
    putAnswers = [{ status: 409, data: { detail: { code: 'reading_list_predecessor_confirmation_required', predecessor_changes: [CHANGE] } } }]
    const bar = await editAndSave()

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument())
    expect(within(bar).getByText('Unsaved changes')).toBeInTheDocument()
    expectDraftKept(bar)
    expect(transport.calls(PUT)).toHaveLength(1)
  })
})
