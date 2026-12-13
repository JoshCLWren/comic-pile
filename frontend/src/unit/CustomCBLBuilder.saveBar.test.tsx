import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  makeSeriesSkipChanges,
  makeUltimateUniverseList,
  UBP_THREAD_ID,
  ubpEntryIds,
  ULTIMATE_UNIVERSE_LIST_ID,
} from './fixtures/ultimateUniverseConfirmation'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'
import type { LedgerResponse, RecordedRequest } from '../test/network-budget/requestLedger'
import type { CustomCBL, CustomCBLWrite } from '../services/api-custom-cbl'

const LIST_PATH = `/api/v2/reading-lists/${ULTIMATE_UNIVERSE_LIST_ID}`
let transport: ReadingListTransport
let currentList: CustomCBL

function savedWithUbpSkipped(list: CustomCBL): CustomCBL {
  return {
    ...list,
    entries: list.entries.map((entry) =>
      entry.thread_id === UBP_THREAD_ID ? { ...entry, skipped: true } : entry,
    ),
  }
}

function readerFor(list: CustomCBL) {
  return {
    entries: list.entries.map((entry) => ({
      ...entry,
      availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
      explanation: null,
    })),
  }
}

function installTransport(save: (request: RecordedRequest) => LedgerResponse | Promise<LedgerResponse>) {
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(currentList)] }),
    [`GET ${LIST_PATH}`]: () => ({ data: currentList }),
    [`GET ${LIST_PATH}/reader`]: () => ({ data: readerFor(currentList) }),
    [`GET ${LIST_PATH}/replacement-snapshots/latest`]: () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
    [`PUT ${LIST_PATH}`]: save,
  })
}

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CustomCBLBuilder initialListId={ULTIMATE_UNIVERSE_LIST_ID} lockListSelection />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function status(): HTMLElement {
  return screen.getByTestId('reading-list-save-status')
}

function saveButton(): HTMLElement {
  return screen.getByTestId('reading-list-save-button')
}

function discardButton(): HTMLElement {
  return screen.getByTestId('reading-list-discard-button')
}

async function loadEditor() {
  renderBuilder()
  await screen.findByText('Ultimate Black Panther #1')
}

function skipUbpSeries() {
  fireEvent.click(screen.getByLabelText('Skip Ultimate Black Panther series in this list'))
}

describe('Reading List persistent save bar', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

  beforeEach(() => {
    fetchCards.mockReset()
    fetchCards.mockResolvedValue([])
    currentList = makeUltimateUniverseList()
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  it('starts clean, turns dirty with the draft, and shows saving only until the server confirms', async () => {
    let resolveSave!: (response: LedgerResponse) => void
    installTransport(() => new Promise<LedgerResponse>((resolve) => { resolveSave = resolve }))
    await loadEditor()

    expect(status()).toHaveTextContent('Saved')
    expect(saveButton()).toBeDisabled()
    expect(discardButton()).toBeDisabled()

    skipUbpSeries()
    expect(status()).toHaveTextContent('Unsaved changes')
    expect(saveButton()).toBeEnabled()
    expect(discardButton()).toBeEnabled()

    // Move to page 2 before saving: the save must not reset the selected page.
    const navigation = screen.getByLabelText('Reading List navigation')
    fireEvent.click(within(navigation).getByRole('button', { name: 'Next 30' }))
    expect(within(navigation).getByRole('button', { name: 'Previous 30' })).toBeEnabled()

    // A same-tick double click must still produce exactly one write.
    fireEvent.click(saveButton())
    fireEvent.click(saveButton())
    await waitFor(() => expect(transport.calls(`PUT ${LIST_PATH}`)).toHaveLength(1))
    expect(status()).toHaveTextContent('Saving…')
    expect(saveButton()).toBeDisabled()
    expect(discardButton()).toBeDisabled()

    const saved = savedWithUbpSkipped(currentList)
    currentList = saved
    resolveSave({ data: saved })
    await waitFor(() => expect(status()).toHaveTextContent('Saved'))
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
    expect(saveButton()).toBeDisabled()

    const payload = jsonBody<CustomCBLWrite>(transport.calls(`PUT ${LIST_PATH}`)[0]!)
    expect(payload.issue_ids).toEqual(currentList.entries.map(entry => entry.issue_id))
    expect(payload.expected_updated_at).toBe(makeUltimateUniverseList().updated_at)
    const ubpIds = ubpEntryIds(makeUltimateUniverseList())
    expect(ubpIds).toHaveLength(23)
    for (const issueId of ubpIds) expect(payload.entry_intents?.[issueId]?.skipped).toBe(true)
    const untouched = currentList.entries.find(entry => entry.thread_id !== UBP_THREAD_ID)!
    expect(payload.entry_intents?.[untouched.issue_id]?.skipped).toBe(false)
  })

  it('keeps the draft, shows the failure, and allows a retry when the save fails', async () => {
    installTransport(() => ({ status: 500, data: { detail: 'The Reading List store is unavailable.' } }))
    await loadEditor()
    skipUbpSeries()
    fireEvent.click(saveButton())

    await waitFor(() => expect(status()).toHaveTextContent('Save failed'))
    expect(screen.getByRole('alert')).toHaveTextContent('The Reading List store is unavailable.')
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
    expect(saveButton()).toBeEnabled()

    transport.handlers[`PUT ${LIST_PATH}`] = () => ({ data: savedWithUbpSkipped(currentList) })
    fireEvent.click(saveButton())
    await waitFor(() => expect(status()).toHaveTextContent('Saved'))
  })

  it('keeps a canceled confirmation as a draft and only writes confirmed changes', async () => {
    const changes = makeSeriesSkipChanges(makeUltimateUniverseList())
    installTransport((request) => {
      const saved = savedWithUbpSkipped(currentList)
      if (jsonBody<CustomCBLWrite>(request).confirmed_predecessor_changes) return { data: saved }
      return { status: 409, data: { detail: { code: 'reading_list_predecessor_confirmation_required', predecessor_changes: changes } } }
    })
    await loadEditor()
    skipUbpSeries()

    fireEvent.click(saveButton())
    let dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(status()).toHaveTextContent('Confirm waiting changes to save')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument())
    expect(status()).toHaveTextContent('Unsaved changes')
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()

    fireEvent.click(saveButton())
    dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm and save' }))
    await waitFor(() => expect(status()).toHaveTextContent('Saved'))
    const writes = transport.calls(`PUT ${LIST_PATH}`).map(request => jsonBody<CustomCBLWrite>(request))
    expect(writes).toHaveLength(3)
    expect(writes[0]!.confirmed_predecessor_changes).toBeUndefined()
    expect(writes[1]!.confirmed_predecessor_changes).toBeUndefined()
    expect(writes[2]!.confirmed_predecessor_changes).toEqual(changes)
  })

  it('discards the whole draft back to the saved list without writing', async () => {
    installTransport(() => ({ data: currentList }))
    await loadEditor()
    skipUbpSeries()
    expect(status()).toHaveTextContent('Unsaved changes')

    fireEvent.click(discardButton())
    await waitFor(() => expect(status()).toHaveTextContent('Saved'))
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).not.toBeChecked()
    expect(transport.calls(`PUT ${LIST_PATH}`)).toHaveLength(0)
  })
})
