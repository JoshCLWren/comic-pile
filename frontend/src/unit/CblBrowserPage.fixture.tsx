import { LocationProbe, HistoryBackProbe } from './CblBrowserPage.fixture-components'
import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import type { PropsWithChildren } from 'react'
import { afterEach, beforeEach, expect } from 'vitest'
import CblBrowserPage from '../pages/CblBrowserPage'
import type {
  CBLAdoptionCommitResult,
  CBLAdoptionPreview,
  CBLCatalogBrowsePage,
  CBLSourceReadingListRelationshipsResponse,
  CBLOverlapDecision,
} from '../services/api-cbl-sources'
import type { CustomCBL } from '../services/api-custom-cbl'
import type {
  ReadingGraphPreview,
  ReadingGraphPreviewRequest,
} from '../services/api-reading-graph'
import type {
  HandlerMap,
  LedgerResponse,
  RecordedRequest,
} from '../test/network-budget/requestLedger'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import type { AuthUser } from '../types'
import {
  installReadingListTransport,
  jsonBody,
  type ReadingListTransport,
} from './testUtils/readingListTransport'
import { isNumber, isObject } from '../utils/runtimeChecks'
import { withoutOverlap } from './readingGraphFixture'
import {
  browsePage,
  commitResult,
  preview,
  searchPage,
  sourceDetail,
} from './CblBrowserPage.fixture-data'

export interface BrowseCall {
  folder: string
  query: string
  page: number
  pageSize: number
}

/**
 * Body `createCblSourcesApi.commitPayload` sends for one adoption commit:
 * service choices expanded to include/exclude wire decisions, with
 * `list_version` omitted when the reader has no saved version.
 */
export interface CblAdoptionCommitWirePayload {
  entry_decisions: Record<string, 'include' | 'exclude'>
  series_decisions: never[]
  series_overrides: Array<{ cbl_position: number; decision: 'include' | 'exclude' }>
  overlap_decisions: CBLOverlapDecision[]
  content_hash: string
  revision_sha: string
  list_version?: number
  idempotency_key?: string
}

type BrowseResponder = (call: BrowseCall, request: RecordedRequest) => LedgerResponse | Promise<LedgerResponse>
type PreviewResponder = (sourceId: number) => LedgerResponse | Promise<LedgerResponse>
type RelationshipsResponder = (sourceId: number) => LedgerResponse | Promise<LedgerResponse>
type GraphResponder = (
  sourceId: number,
  body: ReadingGraphPreviewRequest,
) => LedgerResponse | Promise<LedgerResponse>
type CommitResponder = (
  listId: number,
  body: CblAdoptionCommitWirePayload,
) => LedgerResponse | Promise<LedgerResponse>
type OwnedListResponder = (listId: number) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let browseResponder: BrowseResponder
let browseQueue: BrowseResponder[]
let previewResponder: PreviewResponder
let relationshipsResponder: RelationshipsResponder
let relationshipsQueue: RelationshipsResponder[]
let graphResponder: GraphResponder
let commitResponder: CommitResponder
let commitQueue: CommitResponder[]
let ownedListResponder: OwnedListResponder | null
const ownedLists = new Map<number, CustomCBL>()

function resetResponders(): void {
  browseResponder = () => ({ data: browsePage() })
  browseQueue = []
  previewResponder = (sourceId) => ({
    data: { ...preview(), source: { ...preview().source, source_list_id: sourceId } },
  })
  relationshipsResponder = () => ({
    data: {
      source_id: 7,
      source_revision_sha: 'abcdef1234567890',
      source_occurrence_count: 2,
      relationships: [],
    } satisfies CBLSourceReadingListRelationshipsResponse,
  })
  relationshipsQueue = []
  graphResponder = () => ({ data: withoutOverlap() })
  commitResponder = () => ({ data: commitResult() })
  commitQueue = []
  ownedListResponder = null
  ownedLists.clear()
}

export function serveBrowse(page: CBLCatalogBrowsePage): void {
  browseResponder = () => ({ data: page })
}

export function serveBrowseResponder(responder: BrowseResponder): void {
  browseResponder = responder
}

export function queueBrowseResponder(responder: BrowseResponder): void {
  browseQueue.push(responder)
}

export function servePreview(value: CBLAdoptionPreview): void {
  previewResponder = () => ({ data: value })
}

export function servePreviewResponder(responder: PreviewResponder): void {
  previewResponder = responder
}

export function serveRelationships(
  value: CBLSourceReadingListRelationshipsResponse,
): void {
  relationshipsResponder = () => ({ data: value })
}

export function queueRelationshipsResponder(
  responder: RelationshipsResponder,
): void {
  relationshipsQueue.push(responder)
}

export function serveGraphPreview(value: ReadingGraphPreview): void {
  graphResponder = () => ({ data: value })
}

export function serveGraphResponder(responder: GraphResponder): void {
  graphResponder = responder
}

export function serveCommit(result: CBLAdoptionCommitResult): void {
  commitResponder = () => ({ data: result })
}

export function serveCommitResponder(responder: CommitResponder): void {
  commitResponder = responder
}

export function queueCommitResponder(responder: CommitResponder): void {
  commitQueue.push(responder)
}

export function serveOwnedList(list: CustomCBL): void {
  ownedLists.set(list.id, list)
  transport.handlers[`GET /api/v2/reading-lists/${list.id}`] = (request) =>
    ownedListResponse(pathId(request.path, /^\/api\/v2\/reading-lists\/(\d+)$/))
  transport.handlers[`GET /api/v2/reading-lists/${list.id}/sharedDefinition`] = () => ({
    data: { definition: null },
  })
}

export function serveOwnedListResponder(responder: OwnedListResponder): void {
  ownedListResponder = responder
}

function ownedListResponse(listId: number): LedgerResponse | Promise<LedgerResponse> {
  if (ownedListResponder) return ownedListResponder(listId)
  const list = ownedLists.get(listId)
  if (list) return { data: list }
  return { status: 404, data: { detail: 'Owned Reading List not found.' } }
}

function pathId(path: string, pattern: RegExp): number {
  const match = pattern.exec(path)
  return match?.[1] ? Number(match[1]) : 0
}

function decodeBrowseCall(request: RecordedRequest): BrowseCall {
  const filter = request.query.filter?.[0] ?? 'folder:'
  const folder = filter.startsWith('folder:') ? filter.slice('folder:'.length) : ''
  const query = filter.startsWith('q:') ? filter.slice(2) : ''
  let page = 1
  let pageSize = Number(request.query.page_size?.[0] ?? 50)
  const token = request.query.page_token?.[0]
  if (token) {
    try {
      const parsed: unknown = JSON.parse(decodeBase64Url(token))
      if (isObject(parsed)) {
        if (isNumber(parsed.p)) page = parsed.p
        if (isNumber(parsed.s)) pageSize = parsed.s
      }
    } catch {
      // A token the real service issued always decodes; keep the page defaults.
    }
  }
  return { folder, query, page, pageSize }
}

function decodeBase64Url(token: string): string {
  const base64 = token.replace(/-/g, '+').replace(/_/g, '/')
  const padded = base64.padEnd(Math.ceil(base64.length / 4) * 4, '=')
  const binary = atob(padded)
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0))
  return new TextDecoder().decode(bytes)
}

function requestsWhere(
  method: string,
  pattern: RegExp,
): Array<{ request: RecordedRequest; id: number }> {
  return transport.ledger
    .requests()
    .filter((request) => request.method === method && pattern.test(request.path))
    .map((request) => ({ request, id: pathId(request.path, pattern) }))
}

export function browseCalls(): BrowseCall[] {
  return transport
    .calls('GET /api/v2/cblSources')
    .map((request) => decodeBrowseCall(request))
}

export function lastBrowseCall(): BrowseCall | undefined {
  return browseCalls().at(-1)
}

export function previewRequestIds(): number[] {
  return requestsWhere('GET', /^\/api\/v2\/cblSources\/(\d+)\/adoptionPreview$/).map(
    ({ id }) => id,
  )
}

export function relationshipsRequestIds(): number[] {
  return requestsWhere(
    'GET',
    /^\/api\/v2\/cblSources\/(\d+)\/readingListRelationships$/,
  ).map(({ id }) => id)
}

export function graphCalls(): Array<{ id: number; body: ReadingGraphPreviewRequest }> {
  return requestsWhere('POST', /^\/api\/v2\/cblSources\/(\d+):previewReadingGraph$/).map(
    ({ request, id }) => ({ id, body: jsonBody<ReadingGraphPreviewRequest>(request) }),
  )
}

export function lastGraphCall(): { id: number; body: ReadingGraphPreviewRequest } | undefined {
  return graphCalls().at(-1)
}

export function commitCalls(): Array<{ id: number; body: CblAdoptionCommitWirePayload }> {
  return requestsWhere('POST', /^\/api\/v2\/reading-lists\/(\d+)\/adoption-commits$/).map(
    ({ request, id }) => ({ id, body: jsonBody<CblAdoptionCommitWirePayload>(request) }),
  )
}

export function planCallCount(): number {
  return transport.ledger
    .requests()
    .filter((request) => request.path.endsWith(':planAdoption')).length
}

export function ownedListRequestIds(): number[] {
  return requestsWhere('GET', /^\/api\/v2\/reading-lists\/(\d+)$/).map(({ id }) => id)
}

export const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
})

function queryWrapper({ children }: PropsWithChildren) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

/**
 * Real-auth seam for suites that must exercise reader binding (#7110 repair):
 * the value's `user` is the caller's own object, so a test can switch the
 * account mid-flight by mutating `id` and re-rendering — exactly what a real
 * session switch looks like to `useCblCommit`, with no module mocking.
 */
function authContextValue(user: AuthUser): AuthContextValue {
  return {
    authState: {
      status: 'authenticated',
      isLoading: false,
      user,
      error: null,
      retryCount: 0,
      lastRetryAt: null,
    },
    isAuthenticated: true,
    isLoading: false,
    user,
    login: async () => undefined,
    logout: () => undefined,
    revalidateSession: async () => undefined,
    recoverSession: async () => undefined,
    retryAuth: async () => undefined,
    clearAuthError: () => undefined,
  }
}

export function renderPage(
  initialEntry: string | string[] = '/cbl-sources',
  authUser?: AuthUser,
  previousEntries: string[] = [],
) {
  // `Array.isArray` is a type guard, so callers may pass one entry or a
  // route stack (multi-entry navigation tests).
  const entries = Array.isArray(initialEntry)
    ? initialEntry
    : [...previousEntries, initialEntry]
  const element = (
    <MemoryRouter initialEntries={entries}>
      <Routes>
        <Route
          path="/cbl-sources"
          element={
            <>
              <CblBrowserPage />
              <LocationProbe />
              <HistoryBackProbe />
            </>
          }
        />
        <Route
          path="/reading-lists"
          element={
            <>
              <CblBrowserPage />
              <LocationProbe />
            </>
          }
        />
        <Route path="/reading-lists/:id" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>
  )
  if (!authUser) return render(element, { wrapper: queryWrapper })
  const value = authContextValue(authUser)
  function authWrapper({ children }: PropsWithChildren) {
    return (
      <QueryClientProvider client={queryClient}>
        <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
      </QueryClientProvider>
    )
  }
  return render(element, { wrapper: authWrapper })
}

export { browsePage, commitResult, entry, ownedList, preview, searchPage, source, sourceDetail } from './CblBrowserPage.fixture-data'

function installFixtureTransport(): void {
  const handlers: HandlerMap = {
    'GET /api/v2/cblSources': (request) =>
      (browseQueue.shift() ?? browseResponder)(decodeBrowseCall(request), request),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  for (const id of [7, 8]) {
    handlers[`GET /api/v2/cblSources/${id}`] = () => ({ data: sourceDetail(id) })
    handlers[`GET /api/v2/cblSources/${id}/adoptionPreview`] = () => previewResponder(id)
    handlers[`GET /api/v2/cblSources/${id}/readingListRelationships`] = () =>
      (relationshipsQueue.shift() ?? relationshipsResponder)(id)
    handlers[`POST /api/v2/cblSources/${id}:previewReadingGraph`] = (request) =>
      graphResponder(id, jsonBody<ReadingGraphPreviewRequest>(request))
    handlers[`POST /api/v2/cblSources/${id}:planAdoption`] = () => ({ data: preview() })
    handlers[`POST /api/v2/reading-lists/${id}/adoption-commits`] = (request) =>
      (commitQueue.shift() ?? commitResponder)(
        id,
        jsonBody<CblAdoptionCommitWirePayload>(request),
      )
  }
  for (const id of [900, 901]) {
    handlers[`GET /api/v2/reading-lists/${id}`] = () => ownedListResponse(id)
    handlers[`GET /api/v2/reading-lists/${id}/sharedDefinition`] = () => ({
      data: { definition: null },
    })
  }
  transport = installReadingListTransport(handlers)
}

beforeEach(() => {
  queryClient.clear()
  localStorage.clear()
  resetResponders()
  installFixtureTransport()
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  expect(unhandled).toEqual([])
})

export async function searchFor(user: ReturnType<typeof userEvent.setup>, term = 'ultimate') {
  serveBrowse(searchPage(term))
  await user.type(screen.getByLabelText('Search source lists'), term)
  await user.click(screen.getByRole('button', { name: 'Search' }))
  await waitFor(() => {
    expect(screen.getByRole('button', { name: /Ultimate Universe/ })).toBeInTheDocument()
  })
}

export async function selectSource(user: ReturnType<typeof userEvent.setup>, p = preview()) {
  servePreview(p)
  await user.click(screen.getByRole('button', { name: /Ultimate Universe/ }))
  await waitFor(() => {
    expect(screen.getByRole('heading', { name: 'Ultimate Universe' })).toBeInTheDocument()
  })
}

export async function confirmAdd(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Add to my reading lists' }))
  await user.click(
    within(screen.getByRole('dialog')).getByRole('button', { name: 'Add to my reading lists' }),
  )
}

export async function openChecklist(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Customize' }))
}

export async function expandVolume(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
): Promise<void> {
  await user.click(screen.getByRole('button', { name: `Show issues for ${label}` }))
}
