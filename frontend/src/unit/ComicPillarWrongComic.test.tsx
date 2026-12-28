import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import { affinityInsufficientHistory } from './affinityFixtures'

let transport: ReadingListTransport

interface ServedIdentity {
  issue_id: number
  thread_id: number
  thread_title: string
  has_confirmed_identity: boolean
  comicvine_issue_id: string | null
  confirmed_mappings: Array<{ comicvine_id: number | string; status?: string; confidence?: number | null }>
  candidate_mappings: Array<{ comicvine_id: number | string }>
  has_unresolved: boolean
}

let servedIdentity: ServedIdentity

function confirmedIdentity(mappings: ServedIdentity['confirmed_mappings']): ServedIdentity {
  return {
    issue_id: 43,
    thread_id: 7,
    thread_title: 'Stormwatch Vol. 1',
    has_confirmed_identity: true,
    comicvine_issue_id: null,
    confirmed_mappings: mappings,
    candidate_mappings: [],
    has_unresolved: false,
  }
}

beforeEach(() => {
  servedIdentity = confirmedIdentity([{ comicvine_id: 36956 }])
  const handlers: HandlerMap = {
    'GET /api/v2/comicvine/issues/43/identity': () => ({ data: servedIdentity }),
    'GET /api/v2/issues/43/comicvine': () => ({ data: null }),
    'GET /api/v2/issues/43/affinity': () => ({ data: affinityInsufficientHistory(43) }),
    'GET /api/v2/comicvine/search/series': () => ({
      data: { query: '', results: [mockSeries], total_available: 1 },
    }),
    'GET /api/v2/comicvine/series/42/issues': () => ({
      data: { comicvine_volume_id: 42, series_name: 'Stormwatch', issues: [mockIssue] },
    }),
    'POST /api/v2/comicvine/issues/43/identity:confirm': () => ({ data: {} }),
    'POST /api/v2/comicvine/issues/43/identity:replace': () => ({ data: {} }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/issues/43': () => ({
      data: { target_type: 'Issue', target_id: 43, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/7': () => ({
      data: { target_type: 'Thread', target_id: 7, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

const mockSeries = {
  comicvine_volume_id: 42,
  name: 'Stormwatch',
  publisher: 'WildStorm',
  start_year: 1993,
  issue_count: 12,
  site_detail_url: null,
  image_url: null,
}

const mockIssue = {
  comicvine_issue_id: 36956,
  issue_number: '1',
  name: 'The Dark Side',
  cover_date: '1993-01-01',
  store_date: null,
  image_url: null,
  site_detail_url: null,
}

const confirmedThread = {
  id: 7,
  title: 'Stormwatch Vol. 1',
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 12,
  reading_progress: '58.33',
  issue_id: 43,
  issue_number: '43',
  next_issue_id: 43,
  next_issue_number: '43',
  last_rolled_result: null,
}

/** Issue #4450: mapping actions are first-class visible controls (not overflow-only). */
async function openReplaceMapping(): Promise<HTMLElement> {
  return screen.findByRole('button', { name: /Change ComicVine match/i })
}

async function openFirstMatch(): Promise<HTMLElement> {
  return screen.findByRole('button', { name: /Match .* to ComicVine|Review ComicVine match/i })
}

describe('ComicPillar Wrong comic? flow', () => {
  beforeEach(() => {
    servedIdentity = confirmedIdentity([{ comicvine_id: 36956 }])
  })

  it('routes a correction opened via Change ComicVine match to the replace endpoint', async () => {
    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)

    fireEvent.click(await openReplaceMapping())

    expect(await screen.findByRole('dialog')).toBeInTheDocument()

    fireEvent.change(screen.getByPlaceholderText('Search series title or paste a ComicVine URL'), {
      target: { value: 'Stormwatch' },
    })
    await waitFor(() =>
      expect(
        transport.calls('GET /api/v2/comicvine/search/series').some((r) => r.query.q?.[0] === 'Stormwatch'),
      ).toBe(true),
    )
    expect(
      transport.calls('GET /api/v2/comicvine/search/series').find((r) => r.query.q?.[0] === 'Stormwatch')?.query,
    ).toMatchObject({ limit: ['10'], offset: ['0'], issue_id: ['43'] })
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())

    fireEvent.click(screen.getByText('#1'))
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Match' }))

    await waitFor(() => expect(transport.calls('POST /api/v2/comicvine/issues/43/identity:replace')).toHaveLength(1))
    expect(jsonBody(transport.calls('POST /api/v2/comicvine/issues/43/identity:replace')[0]!)).toEqual({
      comicvine_issue_id: 36956,
    })
    expect(transport.calls('POST /api/v2/comicvine/issues/43/identity:confirm')).toEqual([])
  })

  it('routes a first-time match via Match comic to the confirm endpoint', async () => {
    servedIdentity = { ...confirmedIdentity([]), has_confirmed_identity: false, comicvine_issue_id: null }

    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)

    fireEvent.click(await openFirstMatch())

    expect(await screen.findByRole('dialog')).toBeInTheDocument()

    fireEvent.change(screen.getByPlaceholderText('Search series title or paste a ComicVine URL'), {
      target: { value: 'Stormwatch' },
    })
    await waitFor(() =>
      expect(
        transport.calls('GET /api/v2/comicvine/search/series').some((r) => r.query.q?.[0] === 'Stormwatch'),
      ).toBe(true),
    )
    expect(
      transport.calls('GET /api/v2/comicvine/search/series').find((r) => r.query.q?.[0] === 'Stormwatch')?.query,
    ).toMatchObject({ limit: ['10'], offset: ['0'], issue_id: ['43'] })
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())

    fireEvent.click(screen.getByText('#1'))
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Match' }))

    await waitFor(() => expect(transport.calls('POST /api/v2/comicvine/issues/43/identity:confirm')).toHaveLength(1))
    expect(jsonBody(transport.calls('POST /api/v2/comicvine/issues/43/identity:confirm')[0]!)).toEqual({
      comicvine_issue_id: 36956,
    })
    expect(transport.calls('POST /api/v2/comicvine/issues/43/identity:replace')).toEqual([])
  })
})

describe('ComicPillar confirmed mapping display', () => {
  beforeEach(() => {
    servedIdentity = confirmedIdentity([{ comicvine_id: '36956', status: 'confirmed', confidence: null }])
  })

  it('never renders the raw ComicVine mapping ID as visible text', async () => {
    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)

    expect(await screen.findByText('Matched')).toBeInTheDocument()
    expect(screen.queryByText(/ComicVine #\d+/)).not.toBeInTheDocument()
    expect(screen.queryByText(/36956/)).not.toBeInTheDocument()
  })

  it('keeps Change ComicVine match targeting the exact hidden mapping without exposing it', async () => {
    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)

    expect(screen.queryByText(/ComicVine #\d+/)).not.toBeInTheDocument()

    fireEvent.click(await openReplaceMapping())
    expect(await screen.findByRole('dialog')).toBeInTheDocument()

    fireEvent.change(screen.getByPlaceholderText('Search series title or paste a ComicVine URL'), {
      target: { value: 'Stormwatch' },
    })
    fireEvent.click(await screen.findByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())

    fireEvent.click(screen.getByText('#1'))
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Match' }))

    await waitFor(() =>
      expect(transport.calls('POST /api/v2/comicvine/issues/43/identity:replace')).toHaveLength(1),
    )
    expect(jsonBody(transport.calls('POST /api/v2/comicvine/issues/43/identity:replace')[0]!)).toEqual({
      comicvine_issue_id: mockIssue.comicvine_issue_id,
    })
    expect(transport.calls('POST /api/v2/comicvine/issues/43/identity:confirm')).toEqual([])
  })
})
