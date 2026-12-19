import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { queryKeys } from '../query/queryKeys'
import { issueCardsApi } from '../services/issueCardsApi'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

const PUT = 'PUT /api/v2/reading-lists/9'
let transport: ReadingListTransport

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
  return client
}

/** The saved reader projection the editor reads for position and eligibility. */
function readerProjection(list = existingList) {
  return {
    entries: list.entries.map((entry) => ({
      ...entry,
      availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
      explanation: null,
    })),
  }
}

/** A list long enough to paginate (the editor shows 30 entries per page). */
function longList(count = 35) {
  return {
    ...existingList,
    issue_count: count,
    entries: Array.from({ length: count }, (_, index) => ({
      id: 9000 + index,
      position: index,
      issue_id: 40000 + index,
      thread_id: 500 + index,
      series_name: `Series ${String(index + 1).padStart(2, '0')}`,
      issue_number: '1',
      status: 'unread',
      is_checkpoint: false,
      // SAFETY: Type assertion is safe for test data
      checkpoint_target_issue_ids: [] as number[],
      gate: 'none',
      skipped: false,
    })),
  }
}

function serveList(list = existingList) {
  transport.handlers['GET /api/v2/reading-lists'] = () => ({ data: [listSummary(list)] })
  transport.handlers['GET /api/v2/reading-lists/9'] = () => ({ data: list })
  transport.handlers['GET /api/v2/reading-lists/9/reader'] = () => ({ data: readerProjection(list) })
}

/** The one save surface: every assertion about save/discard state reads it. */
async function openBar() {
  const bar = await screen.findByTestId('reading-list-save-bar')
  expect(screen.getAllByTestId('reading-list-save-bar')).toHaveLength(1)
  return bar
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
    'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
    'GET /api/v2/reading-lists/9/reader': () => ({ data: readerProjection() }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
    [PUT]: () => ({ data: { ...existingList, updated_at: '2026-09-14T05:00:00Z' } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Reading List viewport save bar', () => {
  it('is the only save path: the legacy inline Save and Cancel are gone', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()

    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Discard changes' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Save custom CBL' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument()
    expect(screen.getAllByRole('button', { name: 'Save changes' })).toHaveLength(1)
    expect(screen.getAllByRole('button', { name: 'Discard changes' })).toHaveLength(1)
  })

  it('starts clean with disabled actions and a spacer outside the scrolling list', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()

    expect(within(bar).getByText('No unsaved changes')).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(within(bar).getByRole('button', { name: 'Discard changes' })).toBeDisabled()
    expect(screen.getByTestId('reading-list-save-bar-spacer')).toHaveAttribute('aria-hidden', 'true')
    // The bar is not part of the entry list that the reader scrolls through.
    const ordered = screen.getByRole('list', { name: 'Custom CBL ordered issues' })
    expect(ordered).not.toContainElement(bar)
  })

  it('stays the same mounted, operable node while the page scroller moves', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()
    // jsdom has no application shell, so stand in the real page scroller.
    const root = document.createElement('div')
    root.id = 'root'
    document.body.appendChild(root)
    try {
      root.scrollTop = 1200
      fireEvent.scroll(root)
      fireEvent.scroll(window)
      root.scrollTop = 0
      fireEvent.scroll(root)
    } finally {
      root.remove()
    }

    expect(await openBar()).toBe(bar)
    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
    expect(within(bar).getByText('Unsaved changes')).toBeInTheDocument()
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('stays mounted and operable after the list re-renders from the server', async () => {
    const client = renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()

    await act(async () => {
      await client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(9) })
    })
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    expect(await openBar()).toBe(bar)

    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('stays mounted and operable after navigating to another page of entries', async () => {
    const list = longList()
    serveList(list)
    transport.handlers[PUT] = () => ({ data: { ...list, updated_at: '2026-09-14T06:00:00Z' } })
    renderEditor()
    await screen.findByText('Series 01 #1')
    const bar = await openBar()

    const ordered = screen.getByRole('list', { name: 'Custom CBL ordered issues' })
    // The ordered list's own pager is the sibling right after it; the finder
    // above has a second Next 30 for search results.
    // SAFETY: the list renders its pager div as the next element sibling whenever
    // matchedEntries exceeds one page, which this 35-entry list guarantees.
    fireEvent.click(within(ordered.nextElementSibling as HTMLElement).getByRole('button', { name: 'Next 30' }))
    expect(await screen.findByText('Series 31 #1')).toBeInTheDocument()
    expect(screen.queryByText('Series 01 #1')).not.toBeInTheDocument()
    expect(await openBar()).toBe(bar)

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Renamed from page two' } })
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
    await waitFor(() => expect(transport.calls(PUT)).toHaveLength(1))
    expect(jsonBody(transport.calls(PUT)[0]!)).toMatchObject({
      name: 'Renamed from page two',
      issue_ids: list.entries.map((entry) => entry.issue_id),
    })
  })

  it('marks a series-skip edit unsaved, then discards back to the saved draft from the bar', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()
    expect(within(bar).getByText('No unsaved changes')).toBeInTheDocument()

    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
    expect(within(bar).getByText('Unsaved changes')).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeEnabled()
    expect(within(bar).getByRole('button', { name: 'Discard changes' })).toBeEnabled()
    expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()

    fireEvent.click(within(bar).getByRole('button', { name: 'Discard changes' }))
    await waitFor(() => expect(within(bar).getByText('No unsaved changes')).toBeInTheDocument())
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(screen.getByLabelText('Skip Starman series in this list')).not.toBeChecked()
  })

  it('returns focus to the status after discarding a blank name without stealing the next edit', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()
    const name = screen.getByLabelText('Name')
    fireEvent.change(name, { target: { value: '' } })
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
    const discard = within(bar).getByRole('button', { name: 'Discard changes' })
    discard.focus()
    fireEvent.click(discard)
    await waitFor(() => expect(within(bar).getByText('No unsaved changes')).toHaveFocus())

    name.focus()
    fireEvent.change(name, { target: { value: 'Next edit' } })
    expect(name).toHaveFocus()
  })

  it('sends exactly one PUT for a same-tick double activation and announces the saved state from the bar', async () => {
    let settle!: (response: LedgerResponse) => void
    const inFlight = new Promise<LedgerResponse>((resolve) => { settle = resolve })
    transport.handlers[PUT] = () => inFlight
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()
    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))

    const save = within(bar).getByRole('button', { name: 'Save changes' })
    act(() => {
      save.dispatchEvent(new MouseEvent('click', { bubbles: true }))
      save.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })
    await waitFor(() => expect(transport.calls(PUT)).toHaveLength(1))
    expect(jsonBody(transport.calls(PUT)[0]!)).toMatchObject({
      name: existingList.name,
      issue_ids: [26360, 30001],
      entry_intents: {
        26360: { gate: 'none', skipped: true },
        30001: { gate: 'none', skipped: false },
      },
      expected_updated_at: existingList.updated_at,
    })
    expect(within(bar).getByText('Saving changes…')).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()

    settle({
      data: {
        ...existingList,
        updated_at: '2026-09-14T05:00:00Z',
        entries: existingList.entries.map((entry) => entry.thread_id === 180 ? { ...entry, skipped: true } : entry),
      },
    })
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('keeps the draft editable and reports failure from the bar when the save fails', async () => {
    transport.handlers[PUT] = () => ({ status: 500, data: { detail: 'Save exploded' } })
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()
    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))

    expect(await within(bar).findByText('Save failed')).toBeInTheDocument()
    expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()
    expect(screen.getByLabelText('Name')).toBeEnabled()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeEnabled()

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Renamed after failure' } })
    expect(screen.getByLabelText('Name')).toHaveValue('Renamed after failure')
    expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()

    // A failure releases the duplicate-submit guard: the retry actually writes.
    transport.handlers[PUT] = () => ({ data: { ...existingList, name: 'Renamed after failure' } })
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    expect(transport.calls(PUT)).toHaveLength(2)
  })

  it('disables Save while the draft has no name', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    const bar = await openBar()

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: '' } })
    expect(within(bar).getByText('Unsaved changes')).toBeInTheDocument()
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Renamed list' } })
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeEnabled()
  })
})
