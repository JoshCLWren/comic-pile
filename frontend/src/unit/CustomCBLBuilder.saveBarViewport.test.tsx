/**
 * Issue #6925: saving from a middle page of a long Reading List never moves
 * the reader. The page, the app scroller offset and keyboard focus survive a
 * save attempt, a failed save and a successful save; only Discard changes
 * returns to the saved draft.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { APP_SCROLL_ELEMENT_ID } from '../scroll/appScrollElement'
import { captureEditorViewport, restoreEditorViewport } from '../utils/readingListEditorViewport'
import { issueCardsApi } from '../services/issueCardsApi'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

const PUT = 'PUT /api/v2/reading-lists/9'
let transport: ReadingListTransport
let putAnswers: LedgerResponse[]
let scroller: HTMLDivElement

/** 35 entries over two pages; the first entry is read so progress opens on page 1. */
const LONG_LIST = {
  ...existingList,
  issue_count: 35,
  entries: Array.from({ length: 35 }, (_, index) => ({
    id: 9000 + index,
    position: index,
    issue_id: 40000 + index,
    thread_id: 500 + index,
    series_name: `Series ${String(index + 1).padStart(2, '0')}`,
    issue_number: '1',
    status: index === 0 ? 'read' : 'unread',
    is_checkpoint: false,
    gate: 'none',
    skipped: false,
  })),
}

function savedWith(skippedThreadId: number) {
  return {
    ...LONG_LIST,
    updated_at: '2026-09-14T05:00:00Z',
    entries: LONG_LIST.entries.map((entry) => entry.thread_id === skippedThreadId ? { ...entry, skipped: true } : entry),
  }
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
    { container: scroller.appendChild(document.createElement('div')) },
  )
}

/** Open page 2, park the app scroller mid-page and skip Series 32 there; skipped rows hide, Series 33 stays. */
async function editOnPageTwo() {
  renderEditor()
  await screen.findByText('Series 01 #1')
  const bar = await screen.findByTestId('reading-list-save-bar')
  const ordered = screen.getByRole('list', { name: 'Custom CBL ordered issues' })
  // SAFETY: the ordered list renders its pager as the next sibling whenever it spans more than one page, as 35 entries do.
  fireEvent.click(within(ordered.nextElementSibling as HTMLElement).getByRole('button', { name: 'Next 30' }))
  expect(await screen.findByText('Series 33 #1')).toBeInTheDocument()
  scroller.scrollTop = 640
  fireEvent.click(screen.getByLabelText('Skip Series 32 series in this list'))
  expect(screen.queryByText('Series 32 #1', { selector: 'ol li *' })).not.toBeInTheDocument()
  return bar
}

function expectStillOnPageTwo() {
  const ordered = screen.getByRole('list', { name: 'Custom CBL ordered issues' })
  expect(within(ordered).getByText('Series 33 #1')).toBeInTheDocument()
  expect(within(ordered).queryByText('Series 01 #1')).not.toBeInTheDocument()
  expect(scroller.scrollTop).toBe(640)
}

function expectFocusOnReachableBarControl(bar: HTMLElement) {
  const active = document.activeElement
  expect(active instanceof HTMLElement && bar.contains(active)).toBe(true)
  expect(active).not.toHaveAttribute('disabled')
}

describe('Reading List save bar viewport (#6925)', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    scroller = document.createElement('div')
    scroller.id = 'root'
    // jsdom has no element scrolling; this stand-in moves the offset like a browser does.
    // The editor only scrolls its reveal target with the options form.
    Object.assign(scroller, {
      scrollTo: (options: ScrollToOptions) => { scroller.scrollTop = options.top ?? scroller.scrollTop },
    })
    document.body.appendChild(scroller)
    putAnswers = []
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [listSummary(LONG_LIST)] }),
      'GET /api/v2/reading-lists/9': () => ({ data: LONG_LIST }),
      'GET /api/v2/reading-lists/9/reader': () => ({
        data: { entries: LONG_LIST.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : 'available', explanation: null })) },
      }),
      'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
      [PUT]: () => putAnswers.shift() ?? { data: savedWith(531) },
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    vi.restoreAllMocks()
    scroller.remove()
    expect(unhandled).toEqual([])
  })

  it('keeps page 2, the scroll offset and focus across a save attempt, a failed save and then a successful save', async () => {
    let settle!: (response: LedgerResponse) => void
    const inFlight = new Promise<LedgerResponse>((resolve) => { settle = resolve })
    transport.handlers[PUT] = () => inFlight
    const bar = await editOnPageTwo()
    const save = within(bar).getByRole('button', { name: 'Save changes' })

    save.focus()
    fireEvent.click(save)
    expect(await within(bar).findByText('Saving changes…')).toBeInTheDocument()
    expectStillOnPageTwo()
    settle({ status: 500, data: { detail: 'Reading List storage is unavailable' } })
    expect(await within(bar).findByText('Save failed')).toBeInTheDocument()
    expectStillOnPageTwo()
    expectFocusOnReachableBarControl(bar)
    // The failed save keeps the unsaved draft: the Series 32 skip stays.
    expect(screen.queryByText('Series 32 #1', { selector: 'ol li *' })).not.toBeInTheDocument()
    // The reader can retry: Save is enabled and keeps focus.
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeEnabled()
    expect(document.activeElement).toBe(within(bar).getByRole('button', { name: 'Save changes' }))

    transport.handlers[PUT] = () => ({ data: savedWith(531) })
    within(bar).getByRole('button', { name: 'Save changes' }).focus()
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
    expect(await within(bar).findByText('Changes saved')).toBeInTheDocument()
    expectStillOnPageTwo()
    expectFocusOnReachableBarControl(bar)
    // The successful save persists the draft: the Series 32 skip stays.
    expect(screen.queryByText('Series 32 #1', { selector: 'ol li *' })).not.toBeInTheDocument()
    // The clean draft disables Save and the status line holds focus.
    expect(within(bar).getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(document.activeElement).toBe(within(bar).getByText('Changes saved'))
    expect(transport.calls(PUT)).toHaveLength(2)
  })

  it('keeps page 2, the scroll offset and focus when Refresh latest list reloads after a stale write', async () => {
    putAnswers = [{ status: 409, data: { detail: { code: 'reading_list_stale_write', message: 'Reading list changed' } } }]
    const bar = await editOnPageTwo()
    const save = within(bar).getByRole('button', { name: 'Save changes' })

    save.focus()
    fireEvent.click(save)
    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('Reading list changed')
    expectStillOnPageTwo()
    expectFocusOnReachableBarControl(bar)

    fireEvent.click(within(alert).getByRole('button', { name: 'Refresh latest list' }))
    await waitFor(() => expect(within(bar).queryByRole('alert')).not.toBeInTheDocument())
    expectStillOnPageTwo()
    expectFocusOnReachableBarControl(bar)
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('keeps focus on the bar when Refresh latest list settles after a page change card fetch', async () => {
    let settleCards!: (cards: never[]) => void
    const pageTwoCards = new Promise<never[]>((resolve) => { settleCards = resolve })
    vi.mocked(issueCardsApi.fetchCards).mockImplementation((ids) =>
      ids.includes(40030) ? pageTwoCards : Promise.resolve([]),
    )
    putAnswers = [{ status: 409, data: { detail: { code: 'reading_list_stale_write', message: 'Reading list changed' } } }]
    renderEditor()
    await screen.findByText('Series 01 #1')
    const bar = await screen.findByTestId('reading-list-save-bar')
    fireEvent.click(screen.getByLabelText('Skip Series 02 series in this list'))
    fireEvent.click(within(bar).getByRole('button', { name: 'Save changes' }))
    const alert = await within(bar).findByRole('alert')
    expect(alert).toHaveTextContent('Reading list changed')

    const ordered = screen.getByRole('list', { name: 'Custom CBL ordered issues' })
    // SAFETY: the ordered list renders its pager as the next sibling whenever it spans more than one page, as 35 entries do.
    fireEvent.click(within(ordered.nextElementSibling as HTMLElement).getByRole('button', { name: 'Next 30' }))
    expect(await screen.findByText('Series 33 #1')).toBeInTheDocument()
    scroller.scrollTop = 640
    fireEvent.click(within(alert).getByRole('button', { name: 'Refresh latest list' }))
    await waitFor(() => expect(within(bar).queryByRole('alert')).not.toBeInTheDocument())
    expectStillOnPageTwo()

    await act(async () => {
      settleCards([])
      await pageTwoCards
    })
    expectFocusOnReachableBarControl(bar)
    expect(document.activeElement).toBe(within(bar).getByText('No unsaved changes'))
  })

  it('returns to the saved draft only on Discard changes', async () => {
    const bar = await editOnPageTwo()

    fireEvent.click(within(bar).getByRole('button', { name: 'Discard changes' }))
    await waitFor(() => expect(within(bar).getByText('No unsaved changes')).toBeInTheDocument())
    // Discard reseeds from the saved list, which reopens the reader's progress page.
    expect(await screen.findByText('Series 01 #1')).toBeInTheDocument()
    expect(screen.queryByText('Series 33 #1')).not.toBeInTheDocument()
    expect(transport.calls(PUT)).toHaveLength(0)
    // The discard reseed keeps the app scroller offset (#6925).
    expect(scroller.scrollTop).toBe(640)
    // Discard is an outcome too: focus stays on a reachable bar control.
    expectFocusOnReachableBarControl(bar)
  })
})

describe('Reading List editor viewport helper (#6925)', () => {
  afterEach(() => {
    document.getElementById(APP_SCROLL_ELEMENT_ID)?.remove()
  })

  it('captures the selected page and the app scroller offset', () => {
    const root = document.createElement('div')
    root.id = APP_SCROLL_ELEMENT_ID
    document.body.appendChild(root)
    root.scrollTop = 640

    const viewport = captureEditorViewport(1)

    expect(viewport).toEqual({ page: 1, scrollTop: 640 })
  })

  it('restores a captured offset without the page (discard reseeds the page)', () => {
    const root = document.createElement('div')
    root.id = APP_SCROLL_ELEMENT_ID
    document.body.appendChild(root)
    root.scrollTop = 640
    const viewport = captureEditorViewport(1)
    root.scrollTop = 0

    restoreEditorViewport(viewport)

    expect(root.scrollTop).toBe(640)
  })
})
