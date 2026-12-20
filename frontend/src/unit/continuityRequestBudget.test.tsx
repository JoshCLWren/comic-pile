import { StrictMode } from 'react'
import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterAll, afterEach, beforeEach, describe, expect, it } from 'vitest'
import { AxiosHeaders, type AxiosAdapter } from 'axios'
import api from '../services/api'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'

/**
 * Route request budgets for the Reading List and crossover surfaces
 * (issue #4503, parent #4499; Reading Plan routes retired by #3678). The retired identity inbox has no route or
 * shell probe to budget here.
 *
 * Every assertion is an actual HTTP method + path + sorted query captured at
 * the axios transport adapter, after the app's real request interceptors. The
 * budgets below are the required requests for each route and UI action, so a
 * newly introduced needless call fails the test. Shared tag catalog reads are
 * bounded to at most one occurrence here so it can be removed by its
 * owning change without rewriting these budgets.
 */

type RecordedRequest = {
  method: string
  path: string
  query: Record<string, string[]>
  url: string
}

const requests: RecordedRequest[] = []
const originalAdapter = api.defaults.adapter

type QueryValue = string | number | boolean
type QueryValues = Record<string, QueryValue | QueryValue[]>
type CanonicalQuery = Record<string, string[]>

function canonicalQuery(params: QueryValues | undefined) {
  const query: CanonicalQuery = {}
  if (!params) return query
  for (const key of Object.keys(params).sort()) {
    const value = params[key]
    if (value === undefined || value === null) continue
    const list = Array.isArray(value) ? value : [value]
    query[key] = list.map((entry) => String(entry)).sort()
  }
  return query
}

function canonicalUrl(method: string, path: string, query: CanonicalQuery): string {
  const pairs: string[] = []
  for (const key of Object.keys(query).sort()) {
    for (const value of query[key]) pairs.push(`${encodeURIComponent(key)}=${encodeURIComponent(value)}`)
  }
  return `${method} ${path}${pairs.length ? `?${pairs.join('&')}` : ''}`
}

function responseFor(method: string, path: string, _query: CanonicalQuery) {
  if (method !== 'GET') return undefined
  if (path === '/api/v2/threads') {
    return { threads: [], next_page_token: null, total: 0 }
  }
  if (path === '/api/v2/users/me/preferences') {
    return { user_id: 1, default_reading_list_mode: 'strict' }
  }
  if (path === '/api/v2/readingOrderGroups') return []
  if (path === '/api/v2/releases/sources') return []
  if (path === '/api/v2/releases/sources/candidates') return { candidates: [] }
  if (path === '/api/v2/reading-lists') {
    return [{ id: 7, name: 'List Seven', description: null, mode: 'strict', issue_count: 0, updated_at: '2026-08-12T00:00:00Z' }]
  }
  if (/^\/api\/v2\/reading-lists\/\d+\/reader$/.test(path)) {
    return {
      list_id: Number(path.split('/')[4]),
      name: 'List Seven',
      mode: 'strict',
      entries: [],
    }
  }
  if (/^\/api\/v2\/reading-lists\/\d+$/.test(path)) {
    return {
      id: Number(path.split('/')[4]),
      name: 'List Seven',
      description: null,
      mode: 'strict',
      issue_count: 0,
      updated_at: '2026-08-12T00:00:00Z',
      user_id: 1,
      created_at: '2026-08-12T00:00:00Z',
      entries: [],
    }
  }
  if (/^\/api\/v2\/reading-lists\/\d+\/abandonments$/.test(path)) return { operations: [] }
  if (path === '/api/v2/tags') return { tags: [] }
  return []
}

const recorder: AxiosAdapter = async (config) => {
  const method = (config.method ?? 'get').toUpperCase()
  const path = `${config.baseURL ?? ''}${config.url ?? ''}`
  const query = canonicalQuery(config.params)
  requests.push({ method, path, query, url: canonicalUrl(method, path, query) })
  if (method === 'GET' && /^\/api\/v2\/reading-lists\/\d+\/replacement-snapshots\/latest$/.test(path)) {
    return {
      data: { detail: 'Not Found' },
      status: 404,
      statusText: 'Not Found',
      headers: new AxiosHeaders(),
      config,
    }
  }
  return {
    data: responseFor(method, path, query),
    status: 200,
    statusText: 'OK',
    headers: new AxiosHeaders(),
    config,
  }
}

const GET = (path: string, params: Record<string, string | number> = {}) =>
  canonicalUrl('GET', path, canonicalQuery(params))

const TAGS_CATALOG = GET('/api/v2/tags')
// The editor reads the reader's preferred default list mode once per mount (#7229).
const USER_PREFERENCES = GET('/api/v2/users/me/preferences')
const CUSTOM_LISTS = GET('/api/v2/reading-lists')
const CUSTOM_LIST_SEVEN = GET('/api/v2/reading-lists/7')
const CUSTOM_LIST_SEVEN_ABANDONMENTS = GET('/api/v2/reading-lists/7/abandonments')
const CUSTOM_LIST_SEVEN_REPLACEMENT_UNDO = GET('/api/v2/reading-lists/7/replacement-snapshots/latest')
const CUSTOM_LIST_SEVEN_READER = GET('/api/v2/reading-lists/7/reader')
const CUSTOM_LIST_SEVEN_RELEASE_SOURCES = GET('/api/v2/releases/sources', { list_id: 7 })
const CUSTOM_LIST_SEVEN_RELEASE_CANDIDATES = GET('/api/v2/releases/sources/candidates', { list_id: 7 })

beforeEach(() => {
  requests.length = 0
  api.defaults.adapter = recorder
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

afterAll(() => {
  api.defaults.adapter = originalAdapter
})

function urls(): string[] {
  return requests.map((request) => request.url)
}

function count(url: string): number {
  return urls().filter((recorded) => recorded === url).length
}

function expectExact(expected: string[]) {
  const remaining = [...urls()]
  for (const url of expected) {
    const index = remaining.indexOf(url)
    expect(index, `missing required request ${url}\nrecorded: ${urls().join('\n')}`).toBeGreaterThanOrEqual(0)
    remaining.splice(index, 1)
  }
  // Shared tag catalog reads are bounded separately; nothing else may appear.
  expect(remaining.filter((url) => url !== TAGS_CATALOG), `unexpected requests\nrecorded: ${urls().join('\n')}`).toEqual([])
  expect(count(TAGS_CATALOG), `premature tag catalog reads\nrecorded: ${urls().join('\n')}`).toBeLessThanOrEqual(1)
}

function renderRoute(entry: string, { strict = false } = {}) {
  const tree = (
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/reading-lists" element={<ReadingListEditorPage />} />
        <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
      </Routes>
    </MemoryRouter>
  )
  return render(strict ? <StrictMode>{tree}</StrictMode> : tree)
}

async function settle(minRequests: number) {
  await waitFor(() => expect(requests.length).toBeGreaterThanOrEqual(minRequests))
  await act(async () => {
    await Promise.resolve()
  })
  await act(async () => {
    await Promise.resolve()
  })
}


describe('/reading-lists', () => {
  it('loads the owned list index without fetching an arbitrary list', async () => {
    renderRoute('/reading-lists')
    await screen.findByRole('heading', { name: /^Reading Lists$/ })
    await settle(1)
    // The collection read carries progress and preview ids for every visible
    // list (#6721), so the index opens no reader projection and never fetches
    // an arbitrary list detail route. The builder is not mounted until the
    // reader opens it, so its preferred-default read (#7229) does not fire.
    expectExact([CUSTOM_LISTS])
  })
})

describe('/reading-lists/:id', () => {
  it('cold load requests the list index, selected list, saved reader projection, replacement undo lookup and release sources once', async () => {
    renderRoute('/reading-lists/7')
    await screen.findByRole('heading', { name: 'Edit Reading List' })
    await settle(5)
    // The position summary shows saved eligibility from the existing reader
    // projection (#6737); it shares the reader's cache key, so one read serves both.
    // Release subscriptions live on the canonical List (#3678), so the editor
    // also reads its sources and follow candidates once each.
    // The editor reads abandonment history for the reversible restore affordance.
    // The builder reads the preferred default list mode once per mount (#7229).
    expectExact([
      CUSTOM_LISTS, CUSTOM_LIST_SEVEN, CUSTOM_LIST_SEVEN_READER, CUSTOM_LIST_SEVEN_REPLACEMENT_UNDO,
      CUSTOM_LIST_SEVEN_RELEASE_SOURCES, CUSTOM_LIST_SEVEN_RELEASE_CANDIDATES,
      CUSTOM_LIST_SEVEN_ABANDONMENTS, USER_PREFERENCES,
    ])
  })
})
