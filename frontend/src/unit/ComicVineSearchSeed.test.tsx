import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ComicVineSearchDialog from '../components/ComicVineSearchDialog'
import QueueMapSeriesDialog from '../components/QueueMapSeriesDialog'
import { seriesSearchSeed, stripParenthesizedYears } from '../utils/comicVineSeriesSearch'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const VOLUME = {
  comicvine_volume_id: 20764,
  name: 'Thor',
  publisher: 'Marvel',
  start_year: 1966,
  issue_count: 400,
  site_detail_url: null,
  image_url: null,
}

const ISSUE = {
  id: 1,
  thread_id: 7,
  issue_number: '1',
  status: 'unread',
  read_at: null,
  created_at: '2024-01-01T00:00:00.000Z',
}

let transport: ReadingListTransport | null = null

function searchCalls() {
  return transport!.calls('GET /api/v2/comicvine/search/series')
}

function queueHandlers(options: { hasMore?: boolean } = {}): HandlerMap {
  return {
    'GET /api/v2/threads/7/issues': () => ({
      data: { issues: [ISSUE], total_count: 1, page_size: 100, next_page_token: null },
    }),
    'GET /api/v2/comicvine/search/series': (request) => ({
      data: {
        query: request.query.q?.[0] ?? '',
        results: [VOLUME],
        total_available: 2,
        offset: Number(request.query.offset?.[0] ?? 0),
        limit: Number(request.query.limit?.[0] ?? 20),
        has_more: options.hasMore ?? false,
        next_offset: options.hasMore ? 20 : null,
      },
    }),
  }
}

function issueHandlers(options: { hasMore?: boolean } = {}): HandlerMap {
  return {
    'GET /api/v2/comicvine/search/series': (request) => ({
      data: {
        query: request.query.q?.[0] ?? '',
        results: [VOLUME],
        total_available: 2,
        offset: Number(request.query.offset?.[0] ?? 0),
        limit: Number(request.query.limit?.[0] ?? 10),
        has_more: options.hasMore ?? false,
        next_offset: options.hasMore ? 10 : null,
      },
    }),
  }
}

function queryClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
}

function Provider({ children }: PropsWithChildren) {
  return <QueryClientProvider client={queryClient()}>{children}</QueryClientProvider>
}

function renderQueue(threadTitle: string) {
  return render(
    <QueueMapSeriesDialog
      isOpen
      threadId={7}
      threadTitle={threadTitle}
      onClose={vi.fn()}
      onMapped={vi.fn()}
    />,
    { wrapper: Provider },
  )
}

function renderIssue(threadTitle: string) {
  return render(
    <ComicVineSearchDialog
      isOpen
      issueId={43}
      issueNumber="1"
      threadTitle={threadTitle}
      onClose={vi.fn()}
      onConfirmed={vi.fn()}
    />,
    { wrapper: Provider },
  )
}

function expectNoMappingWrites(issueId = 43) {
  expect(transport!.calls(`POST /api/v2/comicvine/issues/${issueId}/identity:confirm`)).toEqual([])
  expect(transport!.calls(`POST /api/v2/comicvine/issues/${issueId}/identity:replace`)).toEqual([])
  expect(transport!.calls('POST /api/v2/seriesMappings:preview')).toEqual([])
  expect(transport!.calls('POST /api/v2/series-mapping-commits')).toEqual([])
}

describe('ComicVine automatic search seed', () => {
  afterEach(() => {
    if (transport) {
      expect(transport.ledger.unhandled()).toEqual([])
      transport.restore()
      transport = null
    }
  })

  it.each([
    ['Thor (Vol. 1) (1966 - 1996)', 'Thor'],
    ['Thor (1966–1996)', 'Thor'],
    ['Balder the Brave (Vol. 1)', 'Balder the Brave'],
    ['Stormwatch Vol. 1', 'Stormwatch Vol. 1'],
    ['Thor (God of Thunder)', 'Thor (God of Thunder)'],
    ['(1984)', '(1984)'],
    ['(Vol. 1)', '(Vol. 1)'],
  ])('seeds %s as %s without rewriting readable titles', (title, expected) => {
    expect(seriesSearchSeed(title)).toBe(expected)
    expect(stripParenthesizedYears(title)).toBe(expected)
  })

  it.each([
    ['Thor (Vol. 1) (1966 - 1996)', 'Thor'],
    ['Thor (1966–1996)', 'Thor'],
    ['Balder the Brave (Vol. 1)', 'Balder the Brave'],
    ['Stormwatch Vol. 1', 'Stormwatch Vol. 1'],
    ['Thor (God of Thunder)', 'Thor (God of Thunder)'],
    ['(1984)', '(1984)'],
  ])('Queue maps %s with the first request on open and reopen (%s)', async (title, expected) => {
    transport = installReadingListTransport(queueHandlers())
    const first = renderQueue(title)

    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))
    expect(searchCalls()[0]?.query.q?.[0]).toBe(expected)
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue(expected)
    await waitFor(() => expect(screen.getByTestId('queue-map-series-result')).toBeEnabled())
    await waitFor(() => expect(searchCalls().some((call) => call.query.issue_id?.[0] === '1')).toBe(true))
    expectNoMappingWrites()

    first.unmount()
    const baseline = searchCalls().length
    renderQueue(title)
    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(baseline))
    expect(searchCalls().at(-1)?.query.q?.[0]).toBe(expected)
    expectNoMappingWrites()
  })

  it.each([
    ['Thor (Vol. 1) (1966 - 1996)', 'Thor'],
    ['Thor (1966–1996)', 'Thor'],
    ['Balder the Brave (Vol. 1)', 'Balder the Brave'],
    ['Stormwatch Vol. 1', 'Stormwatch Vol. 1'],
    ['Thor (God of Thunder)', 'Thor (God of Thunder)'],
    ['(1984)', '(1984)'],
  ])('issue mapping seeds %s as %s on open and reopen', async (title, expected) => {
    transport = installReadingListTransport(issueHandlers())
    const first = renderIssue(title)

    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))
    expect(searchCalls()[0]?.query.q?.[0]).toBe(expected)
    expect(searchCalls()[0]?.query.issue_id?.[0]).toBe('43')
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toHaveValue(expected)
    expectNoMappingWrites()

    first.unmount()
    const baseline = searchCalls().length
    renderIssue(title)
    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(baseline))
    expect(searchCalls().at(-1)?.query.q?.[0]).toBe(expected)
    expectNoMappingWrites()
  })

  it('keeps reader edits out of seed normalization in Queue', async () => {
    transport = installReadingListTransport(queueHandlers())
    renderQueue('Saga')
    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))

    const typed = 'Thor (Vol. 1) (1966 - 1996)'
    const input = screen.getByTestId('queue-map-series-search-input')
    fireEvent.change(input, { target: { value: typed } })

    await waitFor(() =>
      expect(searchCalls().some((call) => call.query.q?.[0] === typed)).toBe(true),
    )
    expect(input).toHaveValue(typed)
    expectNoMappingWrites()
  })

  it('keeps reader edits and issue scope out of seed normalization in issue mapping', async () => {
    transport = installReadingListTransport(issueHandlers())
    renderIssue('Thor (Vol. 1) (1966 - 1996)')
    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))

    const typed = 'Balder the Brave (Vol. 1)'
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: typed } })

    await waitFor(() =>
      expect(searchCalls().some((call) => call.query.q?.[0] === typed)).toBe(true),
    )
    const last = searchCalls().at(-1)
    expect(last?.query.q?.[0]).toBe(typed)
    expect(last?.query.issue_id?.[0]).toBe('43')
    expectNoMappingWrites()
  })

  it('paginates the seeded Queue search with issue scope', async () => {
    transport = installReadingListTransport(queueHandlers({ hasMore: true }))
    renderQueue('Thor (Vol. 1) (1966 - 1996)')
    await waitFor(() => expect(screen.getByTestId('queue-map-series-load-more')).toBeEnabled())

    fireEvent.click(screen.getByTestId('queue-map-series-load-more'))
    await waitFor(() =>
      expect(searchCalls().some((call) => call.query.offset?.[0] === '20')).toBe(true),
    )
    const nextPage = searchCalls().find((call) => call.query.offset?.[0] === '20')
    expect(nextPage?.query.q?.[0]).toBe('Thor')
    expect(nextPage?.query.issue_id?.[0]).toBe('1')
  })

  it('paginates the seeded issue search with issue scope', async () => {
    transport = installReadingListTransport(issueHandlers({ hasMore: true }))
    renderIssue('Thor (Vol. 1) (1966 - 1996)')
    await waitFor(() => expect(screen.getByTestId('comicvine-load-more')).toBeEnabled())

    fireEvent.click(screen.getByTestId('comicvine-load-more'))
    await waitFor(() =>
      expect(searchCalls().some((call) => call.query.offset?.[0] === '10')).toBe(true),
    )
    const nextPage = searchCalls().find((call) => call.query.offset?.[0] === '10')
    expect(nextPage?.query.q?.[0]).toBe('Thor')
    expect(nextPage?.query.issue_id?.[0]).toBe('43')
  })

  it.each(['reopen', 'switch'])('uses the active seed after mounted Queue context %s', async (transition) => {
    const handlers = queueHandlers()
    transport = installReadingListTransport({ ...handlers, 'GET /api/v2/threads/8/issues': handlers['GET /api/v2/threads/7/issues'] })
    const props = { onClose: vi.fn(), onMapped: vi.fn() }
    const original = { threadId: 7, threadTitle: 'Thor (Vol. 1) (1966 - 1996)' }
    const view = render(<QueueMapSeriesDialog {...props} {...original} isOpen />, { wrapper: Provider })
    await waitFor(() => expect(screen.getByTestId('queue-map-series-result')).toBeEnabled())
    expect(searchCalls()[0]?.query.q?.[0]).toBe('Thor')
    const input = screen.getByTestId('queue-map-series-search-input')
    const typed = 'A Reader Typed Term'
    fireEvent.change(input, { target: { value: typed } })
    await waitFor(() => expect(searchCalls().at(-1)?.query.q?.[0]).toBe(typed))
    expect(input).toHaveValue(typed)

    const at = searchCalls().length
    const isReopen = transition === 'reopen'
    const next = isReopen ? original : { threadId: 8, threadTitle: 'Balder the Brave (Vol. 1)' }
    const expected = isReopen ? 'Thor' : 'Balder the Brave'
    // Expire the cached provider terms without changing timers or awaiting five real minutes.
    const later = 1_700_000_000_000 + 6 * 60_000
    const clock = vi.spyOn(Date, 'now').mockReturnValue(later)
    try {
      if (isReopen) view.rerender(<QueueMapSeriesDialog {...props} {...original} isOpen={false} />)
      view.rerender(<QueueMapSeriesDialog {...props} {...next} isOpen />)
      await waitFor(() => expect(searchCalls().slice(at).some((call) => call.query.q?.[0] === expected)).toBe(true))
      expect(searchCalls()[at]?.query.q?.[0]).toBe(expected)
      expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue(expected)
      expectNoMappingWrites()
    } finally {
      clock.mockRestore()
    }
  })
})
