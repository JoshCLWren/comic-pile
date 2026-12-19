import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter } from 'react-router-dom'
import QueueNextIssueCard from '../pages/QueuePage/QueueNextIssueCard'
import { DirectReadIssuePanel } from '../components/DirectReadIssuePanel'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { IssueCard } from '../services/issueCardsApi'
import type { IssueListResponse } from '../types'

let transport: ReadingListTransport
let listResponder: (query: Record<string, string[]>) => LedgerResponse | Promise<LedgerResponse>
let getResponder: (issueId: number) => LedgerResponse
let cardsResponder: (issueIds: number[]) => LedgerResponse | Promise<LedgerResponse>

const card: IssueCard = {
  issue_id: 37, thread_id: 42, thread_title: 'Hellboy', issue_number: '9',
  status: 'unread', rating: null, mapping_state: 'confirmed',
  has_confirmed_identity: true, cover_image_url: 'https://comicvine.gamespot.com/a/hellboy9.jpg',
}

function issueList(id: number | null): IssueListResponse {
  return {
    // SAFETY: this test fixture deliberately supplies only the id, issue number,
    // and status fields consumed by QueueNextIssueCard; other issue fields are
    // irrelevant to the on-demand resolver assertion below.
    issues: id == null ? [] : [{
      id, thread_id: 42, issue_number: id === 37 ? '9' : '10', status: 'unread',
    }] as IssueListResponse['issues'],
    total_count: id == null ? 0 : 1,
    page_size: 1,
    next_page_token: null,
  }
}

function cardsFor(ids: number[]): IssueCard[] {
  const byId = new Map<number, IssueCard>([
    [37, card],
    [38, { ...card, issue_id: 38, issue_number: '10' }],
    [39, { ...card, issue_id: 39, issue_number: '11' }],
  ])
  return ids.flatMap((id) => {
    const found = byId.get(id)
    return found ? [found] : []
  })
}

function setup(preferredIssueId?: number, issuesRemaining?: number, onMigrate?: () => void) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const Wrapper = ({ children }: { children: ReactNode }) =>
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <MemoryRouter>{children}</MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>
  const ui = preferredIssueId == null
    ? <QueueNextIssueCard threadId={42} threadTitle="Hellboy" issuesRemaining={issuesRemaining} onMigrate={onMigrate} />
    : <DirectReadIssuePanel threadId={42} threadTitle="Hellboy" preferredIssueId={preferredIssueId} />
  return render(ui, { wrapper: Wrapper })
}

function listCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/threads/42/issues')
}
function getCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/issues/37')
}
function cardCalls() {
  return transport.calls('POST /api/v2/issues/cards')
}
async function expectCard(issueLabel: string) {
  const element = await screen.findByTestId('comic-issue-card')
  expect(element).toHaveAttribute('aria-label', `Issue ${issueLabel}`)
  return element
}
function expectNoCard() {
  expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
}

beforeEach(() => {
  listResponder = () => ({ data: issueList(37) })
  getResponder = () => ({ data: issueList(37).issues[0] })
  cardsResponder = (ids) => ({ data: { items: cardsFor(ids) } })
  const handlers: HandlerMap = {
    'GET /api/v2/threads/42/issues': (request) => listResponder(request.query),
    'GET /api/v2/issues/37': () => getResponder(37),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return cardsResponder(body.issue_ids)
    },
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
  }
  for (const issueId of [37, 38, 39]) {
    handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({
      data: { target_type: 'Issue', target_id: issueId, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/issues/${issueId}/reader-context`] = () => ({ data: null })
    handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({
      data: {
        comicvine_issue_id: '9', comicvine_url: null, series_name: 'Hellboy', series_id: null,
        issue_number: '9', name: null, description: 'Hellboy summary.',
        image_url: 'https://comicvine.gamespot.com/a/hellboy9.jpg',
        cover_date: null, store_date: null,
        creators: [], story_arcs: [], related_characters: [], related_teams: [], related_creators: [],
      },
    })
    handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = () => ({
      data: {
        issue_id: issueId, thread_id: 42, thread_title: 'Hellboy', has_confirmed_identity: true,
        comicvine_issue_id: '9', confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    })
  }
  handlers['GET /api/v2/tags/effective/threads/42'] = () => ({
    data: { target_type: 'Thread', target_id: 42, direct_tags: [], effective_tags: [] },
  })
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Queue exact-issue shared actions', () => {
  it('resolves an owned issue ID on demand instead of guessing from a thread number', async () => {
    setup()
    const element = await expectCard('Hellboy #9')
    expect(element).toHaveTextContent('Hellboy #9')
    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!).issue_ids).toEqual([37])
    expect(listCalls()).toHaveLength(1)
    expect(listCalls()[0]!.query.status?.[0]).toBe('unread')
    expect(listCalls()[0]!.query.page_size?.[0]).toBe('1')
    expect(listCalls()[0]!.query.page_token).toBeUndefined()
    expect(screen.getByText(/pending Roll and die are preserved/)).toBeVisible()
  })

  it('opens the same provider details and tags a roll would show for the exact issue (#5751)', async () => {
    setup()
    await expectCard('Hellboy #9')
    // The read surface keeps the shared provider surface a roll shows
    // (#5751: summary, story arcs, creator links, metadata status,
    // Add-to-pile) inside the cover-forward layout, plus that exact issue's
    // tag editor, so a reader can map or inspect credits without rolling first.
    const details = screen.getByTestId('direct-read-comic-details')
    expect(details).toBeInTheDocument()
    expect(screen.getByTestId('direct-read-issue-cover')).toBeInTheDocument()
    expect(document.querySelector('img[src="https://comicvine.gamespot.com/a/hellboy9.jpg"]')).not.toBeNull()
    expect(within(details).getAllByTestId('comic-summary')).toHaveLength(1)
    expect(within(details).getByTestId('direct-read-issue-title')).toHaveTextContent('Hellboy #9')
    expect(within(details).getByRole('button', { name: 'Edit tags' })).toBeInTheDocument()
    expect(transport.ledger.requests().some((r) => r.method === 'GET' && r.path === '/api/v2/tags/effective/issues/37')).toBe(true)
    expect(transport.ledger.requests().some((r) => r.method === 'GET' && r.path === '/api/v2/issues/37/comicvine')).toBe(true)
  })

  it('chooses an alternate owned issue without altering the pending automatic Roll offer', async () => {
    listResponder = (query) => {
      if (query.status?.[0] === 'unread') return { data: issueList(37) }
      return {
        data: {
          ...issueList(37),
          issues: [
            { id: 37, thread_id: 42, issue_number: '9', status: 'unread' },
            { id: 38, thread_id: 42, issue_number: '10', status: 'unread' },
          ],
          page_size: 50,
          total_count: 2,
        },
      }
    }
    setup()
    await expectCard('Hellboy #9')
    fireEvent.click(screen.getByRole('button', { name: 'Choose another owned issue' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Hellboy #10 (unread)' }))
    await waitFor(() => expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('aria-label', 'Issue Hellboy #10'))
    const browseCalls = listCalls().filter((r) => r.query.page_size?.[0] === '50')
    expect(browseCalls.length).toBeGreaterThan(0)
    expect(browseCalls[0]!.query.page_size?.[0]).toBe('50')
    expect(browseCalls[0]!.query.page_token).toBeUndefined()
  })

  it('reports lookup failure with a retry and never fabricates an issue card', async () => {
    let failed = false
    listResponder = () => {
      if (!failed) { failed = true; return { status: 500, data: { detail: 'offline' } } }
      return { data: issueList(37) }
    }
    setup()
    expect(await screen.findByRole('alert')).toHaveTextContent('offline')
    expectNoCard()
    fireEvent.click(screen.getByRole('button', { name: 'Retry issue lookup' }))
    await expectCard('Hellboy #9')
  })

  it('keeps manual actions when card metadata fails and reports no unread issue truthfully', async () => {
    let failed = false
    cardsResponder = (ids) => {
      if (!failed) { failed = true; return { status: 500, data: { detail: 'cover offline' } } }
      return { data: { items: cardsFor(ids) } }
    }
    const view = setup()
    expect(await screen.findByRole('alert')).toHaveTextContent('cover offline')
    await expectCard('Hellboy #9')
    view.unmount()
    listResponder = () => ({ data: issueList(null) })
    setup()
    expect(await screen.findByText(/No unread tracked issue remains\./)).toBeVisible()
  })

  it('uses the exact Roll-offered issue without consulting the Queue frontier', async () => {
    setup(37)
    await expectCard('Hellboy #9')
    expect(getCalls()).toHaveLength(1)
    expect(listCalls()).toEqual([])
  })

  it('refuses a preferred issue that does not belong to the selected series', async () => {
    getResponder = () => ({ data: { ...issueList(37).issues[0]!, thread_id: 999 } })
    setup(37)
    expect(await screen.findByRole('alert')).toHaveTextContent('does not belong to the selected series')
    expectNoCard()
    expect(listCalls()).toEqual([])
    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!).issue_ids).toEqual([37])
  })

  it('reports a failed optional issue browse and retries without losing the current card', async () => {
    let attempts = 0
    listResponder = (query) => {
      if (query.status?.[0] === 'unread') return { data: issueList(37) }
      attempts += 1
      if (attempts === 1) return { status: 500, data: { detail: 'browse temporarily unavailable' } }
      return { data: { ...issueList(37), page_size: 50 } }
    }
    setup()
    await expectCard('Hellboy #9')
    fireEvent.click(screen.getByRole('button', { name: 'Choose another owned issue' }))
    const picker = await screen.findByTestId('direct-read-issue-picker')
    expect(await within(picker).findByRole('alert')).toHaveTextContent('browse temporarily unavailable')
    expect(screen.getByTestId('comic-issue-card')).toBeInTheDocument()
    fireEvent.click(within(picker).getByRole('button', { name: 'Retry' }))
    expect(await within(picker).findByRole('button', { name: 'Hellboy #9 (unread)' })).toBeVisible()
    expect(attempts).toBe(2)
  })

  it('paginates the manual owned-issue picker without falling back to automatic eligibility', async () => {
    const first = issueList(37).issues[0]!
    const second = { ...first, id: 38, issue_number: '10' }
    const third = { ...first, id: 39, issue_number: '11' }
    listResponder = (query) => {
      if (query.status?.[0] === 'unread') return { data: issueList(37) }
      if (query.page_token?.[0] === 'next-owned-page') {
        return { data: { ...issueList(39), issues: [third], total_count: 3, page_size: 50 } }
      }
      return {
        data: {
          ...issueList(37),
          issues: [first, second],
          total_count: 3,
          page_size: 50,
          next_page_token: 'next-owned-page',
        },
      }
    }
    setup()
    await expectCard('Hellboy #9')
    fireEvent.click(screen.getByRole('button', { name: 'Choose another owned issue' }))
    const picker = await screen.findByTestId('direct-read-issue-picker')
    fireEvent.click(await within(picker).findByRole('button', { name: 'Load more issues' }))
    fireEvent.click(await within(picker).findByRole('button', { name: 'Hellboy #11 (unread)' }))
    await waitFor(() => expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('aria-label', 'Issue Hellboy #11'))
    const browseCalls = listCalls().filter((r) => r.query.page_size?.[0] === '50')
    expect(browseCalls[0]!.query.page_token).toBeUndefined()
    expect(browseCalls.at(-1)!.query.page_token?.[0]).toBe('next-owned-page')
  })

  it('disables a second page request while manual issue browsing is still loading', async () => {
    const first = issueList(37).issues[0]!
    const second = { ...first, id: 38, issue_number: '10' }
    let releaseNextPage: (response: LedgerResponse) => void = () => {
      throw new Error('Next page request has not started')
    }
    listResponder = (query) => {
      if (query.status?.[0] === 'unread') return { data: issueList(37) }
      if (query.page_token?.[0] === 'next-page') {
        return new Promise<LedgerResponse>((resolve) => {
          releaseNextPage = resolve
        })
      }
      return {
        data: {
          ...issueList(37),
          issues: [first],
          page_size: 50,
          next_page_token: 'next-page',
        },
      }
    }
    setup()
    await expectCard('Hellboy #9')
    fireEvent.click(screen.getByRole('button', { name: 'Choose another owned issue' }))
    const picker = await screen.findByTestId('direct-read-issue-picker')
    fireEvent.click(await within(picker).findByRole('button', { name: 'Load more issues' }))
    const loading = await within(picker).findByRole('button', { name: 'Loading…' })
    expect(loading).toBeDisabled()
    await act(async () => {
      releaseNextPage({
        data: {
          ...issueList(38),
          issues: [second],
          page_size: 50,
          next_page_token: null,
        },
      })
    })
    expect(await within(picker).findByRole('button', { name: 'Hellboy #10 (unread)' })).toBeVisible()
    expect(within(picker).queryByRole('button', { name: 'Load more issues' })).not.toBeInTheDocument()
  })

  it('keeps a previously read rating editor closed until its saved rating is loaded', async () => {
    getResponder = () => ({ data: { ...issueList(37).issues[0]!, status: 'read' } })
    let publishCards: (cards: IssueCard[]) => void = () => {
      throw new Error('Card request not initialized')
    }
    cardsResponder = () => new Promise<LedgerResponse>((resolve) => {
      publishCards = (cards) => resolve({ data: { items: cards } })
    })
    setup(37)
    expect(await screen.findByText(/Loading the saved rating before editing/)).toBeVisible()
    expectNoCard()
    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!).issue_ids).toEqual([37])
    await act(async () => publishCards([{ ...card, status: 'read', rating: 4.5 }]))
    await expectCard('Hellboy #9')
  })

  it('never opens Edit rating with a guessed value when saved details fail', async () => {
    getResponder = () => ({ data: { ...issueList(37).issues[0]!, status: 'read' } })
    let failed = false
    cardsResponder = (ids) => {
      if (!failed) { failed = true; return { status: 500, data: { detail: 'details offline' } } }
      return { data: { items: cardsFor(ids) } }
    }
    setup(37)
    expect(await screen.findByRole('alert')).toHaveTextContent('details offline')
    expectNoCard()
    expect(screen.getByText(/Retry details before editing/)).toBeVisible()
  })

  it('offers counter-only series with unread comics an explicit migration action', async () => {
    listResponder = () => ({ data: issueList(null) })
    const onMigrate = vi.fn()
    setup(undefined, 3, onMigrate)
    expect(await screen.findByText(/This series has 3 unread comics/)).toBeVisible()
    expect(screen.queryByText(/No unread tracked issue remains/)).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Set up issue tracking' }))
    expect(onMigrate).toHaveBeenCalledExactlyOnceWith()
    expect(cardCalls()).toEqual([])
  })

  it('offers manual tracking when a Roll series has no issue rows and no known count', async () => {
    listResponder = () => ({ data: issueList(null) })
    const onMigrate = vi.fn()
    setup(undefined, undefined, onMigrate)
    expect(await screen.findByText(/No unread issue is individually tracked for this series/)).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Set up issue tracking' }))
    expect(onMigrate).toHaveBeenCalledExactlyOnceWith()
    expect(cardCalls()).toEqual([])
  })

  it('describes one remaining untracked comic accurately before migration', async () => {
    listResponder = () => ({ data: issueList(null) })
    setup(undefined, 1, vi.fn())
    expect(await screen.findByText(/This series has 1 unread comic but no individually tracked unread issue/)).toBeVisible()
    expect(screen.getByRole('button', { name: 'Set up issue tracking' })).toBeEnabled()
    expect(cardCalls()).toEqual([])
  })

  it('does not imply more unread comics for a completed counter-only series', async () => {
    listResponder = () => ({ data: issueList(null) })
    const onMigrate = vi.fn()
    setup(undefined, 0, onMigrate)
    expect(await screen.findByText(/No unread tracked issue remains/)).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Set up issue tracking' })).not.toBeInTheDocument()
    expect(onMigrate).not.toHaveBeenCalled()
  })

  it('recovers an exact offered-issue lookup failure without falling back to Queue eligibility', async () => {
    let failed = false
    getResponder = () => {
      if (!failed) { failed = true; return { status: 500, data: { detail: 'exact issue lookup unavailable' } } }
      return { data: issueList(37).issues[0] }
    }
    setup(37)
    expect(await screen.findByRole('alert')).toHaveTextContent('exact issue lookup unavailable')
    expectNoCard()
    expect(listCalls()).toEqual([])
    fireEvent.click(screen.getByRole('button', { name: 'Retry issue lookup' }))
    await expectCard('Hellboy #9')
    expect(getCalls()).toHaveLength(2)
    expect(listCalls()).toEqual([])
  })

  it('recovers saved read-issue ratings after the cover and rating service returns', async () => {
    getResponder = () => ({ data: { ...issueList(37).issues[0]!, status: 'read' } })
    let failed = false
    cardsResponder = (ids) => {
      if (!failed) { failed = true; return { status: 500, data: { detail: 'rating details unavailable' } } }
      return { data: { items: cardsFor(ids).map((c) => ({ ...c, status: 'read' as const, rating: 4.5 })) } }
    }
    setup(37)
    expect(await screen.findByRole('alert')).toHaveTextContent('rating details unavailable')
    expectNoCard()
    fireEvent.click(screen.getByRole('button', { name: 'Retry details' }))
    await expectCard('Hellboy #9')
    expect(cardCalls()).toHaveLength(2)
  })
})
