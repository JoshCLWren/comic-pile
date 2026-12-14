/**
 * Issue #6924: every save outcome is reachable from the persistent Reading
 * List save bar, beside the control that triggered it, instead of at the
 * bottom of a long editor.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import type { ReadingListPredecessorChange } from '../services/api-custom-cbl'
import { issueCardsApi } from '../services/issueCardsApi'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import { existingList } from './fixtures/customCblFixture'
import {
  installReadingListTransport,
  jsonBody,
  listSummary,
  type ReadingListTransport,
} from './testUtils/readingListTransport'

const PUT = 'PUT /api/v2/reading-lists/9'
const DETAIL = 'GET /api/v2/reading-lists/9'
let transport: ReadingListTransport
let currentList: typeof existingList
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

/** The reader's edit is still the draft, unsaved, after a failed save. */
function expectDraftKept(bar: HTMLElement) {
  expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()
  expect(within(bar).getByRole('button', { name: 'Discard changes' })).toBeEnabled()
  expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeEnabled()
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  currentList = existingList
  putAnswers = []
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(currentList)] }),
    [DETAIL]: () => ({ data: currentList }),
    'GET /api/v2/reading-lists/9/reader': () => ({
      data: { entries: currentList.entries.map((entry) => ({ ...entry, availability: 'available', explanation: null })) },
    }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
    [PUT]: () => putAnswers.shift() ?? { data: { ...currentList, updated_at: '2026-09-14T05:00:00Z' } },
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Reading List save bar feedback (#6924)', () => {
  it('shows a reading cycle in the bar, once, and keeps the draft', async () => {
    putAnswers = [{
      status: 422,
      data: {
        detail: {
          code: 'reading_list_cycle',
          message: 'Reading constraint cycle',
          path: [{
            source_issue_id: 26360,
            source_issue_name: 'Starman #55',
            target_issue_id: 30001,
            target_issue_name: 'All-Star Comics #1',
            origin: 'prerequisite',
            prerequisite_origin: 'manual',
            provenance: [],
          }],
        },
      },
    }]
    const bar = await editAndSave()

    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('This order would create a reading cycle: Starman #55 → All-Star Comics #1.')
    expect(within(bar).getByText('Save failed')).toBeInTheDocument()
    expect(screen.getAllByRole('alert')).toHaveLength(1)
    expect(within(bar).queryByText('Changes saved')).not.toBeInTheDocument()
    expectDraftKept(bar)
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('offers Refresh latest list from the bar after a stale write without dropping the draft', async () => {
    putAnswers = [{
      status: 409,
      data: { detail: { code: 'reading_list_stale_write', message: 'Reading list changed on another device' } },
    }]
    const bar = await editAndSave()

    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('Reading list changed on another device')
    expect(within(bar).getAllByRole('button', { name: 'Refresh latest list' })).toHaveLength(1)
    // The failed write alone never discards the reader's edit.
    expectDraftKept(bar)
    const detailReads = transport.calls(DETAIL).length

    currentList = { ...existingList, name: 'Remote edit', updated_at: '2026-09-14T04:00:00Z' }
    fireEvent.click(within(alert).getByRole('button', { name: 'Refresh latest list' }))
    await waitFor(() => expect(within(bar).queryByRole('alert')).not.toBeInTheDocument())
    expect(transport.calls(DETAIL).length).toBe(detailReads + 1)
    // The explicit refresh adopts the authoritative version and retires the draft.
    expect(await screen.findByDisplayValue('Remote edit')).toBeInTheDocument()
    expect(screen.getByLabelText('Skip Starman series in this list')).not.toBeChecked()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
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
    putAnswers = [
      { status: 409, data: { detail: { code: 'reading_list_predecessor_confirmation_required', predecessor_changes: [CHANGE] } } },
      { data: { ...existingList, updated_at: '2026-09-14T06:00:00Z' } },
    ]
    const bar = await editAndSave()

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(within(bar).getByText('Confirm the waiting changes to save')).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(within(bar).queryByRole('alert')).not.toBeInTheDocument()
    expect(within(bar).queryByText('Changes saved')).not.toBeInTheDocument()

    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm and save' }))
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    const puts = transport.calls(PUT)
    expect(puts).toHaveLength(2)
    expect(jsonBody<{ confirmed_predecessor_changes?: ReadingListPredecessorChange[] }>(puts[1]!).confirmed_predecessor_changes).toEqual([CHANGE])
  })

  it('keeps the draft unsaved and dirty when the reader cancels the confirmation', async () => {
    putAnswers = [
      { status: 409, data: { detail: { code: 'reading_list_predecessor_confirmation_required', predecessor_changes: [CHANGE] } } },
    ]
    const bar = await editAndSave()

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument())
    expectDraftKept(bar)
    expect(within(bar).getByText('Unsaved changes')).toBeInTheDocument()
    expect(within(bar).queryByRole('alert')).not.toBeInTheDocument()
    expect(transport.calls(PUT)).toHaveLength(1)
  })
})
