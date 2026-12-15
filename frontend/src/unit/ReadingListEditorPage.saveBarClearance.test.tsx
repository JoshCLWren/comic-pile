/**
 * Issue #6926: page content that follows the Reading List editor must stay
 * reachable while the fixed save bar is mounted. The bar's in-flow spacer only
 * protects content inside the builder, so the trailing New releases section
 * (and trailing builder alerts) were covered at maximum scroll. The bar now
 * publishes its measured height on the shell; `layout.css` adds the clearance
 * to `<main>` and the marker comes off when the bar leaves.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { releaseSubscriptionsApi } from '../services/api-release-subscriptions'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport
let shell: HTMLDivElement

function renderEditorPage() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/reading-lists/9']}>
        <Routes>
          <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
    { container: shell.appendChild(document.createElement('div')) },
  )
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  vi.spyOn(releaseSubscriptionsApi, 'list').mockResolvedValue([{
    source_id: 7, list_id: 9, thread_id: 500, external_identity_id: 1,
    provider_volume_id: 'v1', provider_title: 'Followed Volume',
    provider_publisher: 'Pub', provider_start_year: 2020, provider_issue_count: 40,
    enabled: true, last_synced_at: null,
  }])
  vi.spyOn(releaseSubscriptionsApi, 'candidates').mockResolvedValue({
    candidates: [{
      thread_id: 501, thread_title: 'Series 02 thread', external_identity_id: 2,
      provider_volume_id: 'v2', provider_title: 'Candidate Volume',
      provider_publisher: 'Pub', provider_start_year: 2021, provider_issue_count: 12,
      enableable: true,
    }],
  })
  shell = document.createElement('div')
  shell.dataset.appShellReady = 'true'
  document.body.appendChild(shell)
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
    'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
    'GET /api/v2/reading-lists/9/abandonments': () => ({ data: { operations: [] } }),
    'GET /api/v2/reading-lists/9/reader': () => ({
      data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: 'available', explanation: null })) },
    }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'POST /api/v2/queue-exclusions/status:check': () => ({ data: { excluded_thread_ids: [], active_thread_ids: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  shell.remove()
  expect(unhandled).toEqual([])
})

describe('Reading List editor page clearance (#6926)', () => {
  it('keeps the trailing New releases section reachable and adds no request for the bar', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const view = renderEditorPage()
    await screen.findByText('Starman #55')
    const bar = await screen.findByTestId('reading-list-save-bar')
    // Everything after the editor is on the page and operable while the bar is up.
    expect(screen.getByRole('heading', { name: 'New releases' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Follow Candidate Volume' })).toBeInTheDocument()
    expect(bar).toBeInTheDocument()
    // The mounted bar added no shell clearance marker before any measurement in
    // jsdom (offsetHeight is 0), and rendering itself issued no fetch.
    expect(shell.dataset.savingBarHeight).toBeUndefined()
    expect(fetchSpy).not.toHaveBeenCalled()
    view.unmount()
  })

  it('publishes the measured height to the shell and clears it when the editor unmounts', async () => {
    const observers: Array<() => void> = []
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: () => void) { observers.push(callback) }
      observe() {}
      disconnect() {}
    })
    const view = renderEditorPage()
    await screen.findByText('Starman #55')
    const bar = await screen.findByTestId('reading-list-save-bar')
    act(() => {
      Object.defineProperty(bar, 'offsetHeight', { configurable: true, value: 164 })
      observers.forEach((notify) => notify())
    })
    expect(shell.dataset.savingBarHeight).toBe('true')
    expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('164px')
    expect(screen.getByTestId('reading-list-save-bar-spacer').style.height).toBe('calc(164px + 1rem)')

    view.unmount()
    await waitFor(() => expect(shell.dataset.savingBarHeight).toBeUndefined())
    expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('')
  })
})
