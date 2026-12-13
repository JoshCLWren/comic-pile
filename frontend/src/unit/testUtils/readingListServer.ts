import { vi, type Mock } from 'vitest'
import type {
  CustomCBL,
  CustomCBLWrite,
  ReplacementCommitPayload,
  ReplacementPreviewPayload,
  ReplacementUndoPayload,
} from '../../services/api-custom-cbl'
import type { HandlerMap, LedgerResponse } from '../../test/network-budget/requestLedger'
import { isObject } from '../../utils/runtimeChecks'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './readingListTransport'

/** A JSON response body, the exported XML text, or nothing (204). */
type Payload = object | string | null | undefined
/** Answer for a route, called with its IDs and then the parsed request body. */
type Answer<Args extends Array<number | string | object>> = Mock<(...args: Args) => Payload | Promise<Payload>>

/**
 * Server double for the Reading List editor (#2407).
 *
 * The editor's real services and axios pipeline run over the network ledger.
 * Each route parses the request the service actually sent and hands the list
 * ID and JSON body to one of these answer functions, so a test can sequence
 * responses with `mockResolvedValueOnce` and check the payload on the wire
 * with `toHaveBeenCalledWith`.
 */
export interface ReadingListServer {
  list: Answer<[]>
  get: Answer<[listId: number]>
  create: Answer<[body: CustomCBLWrite]>
  update: Answer<[listId: number, body: CustomCBLWrite]>
  delete: Answer<[listId: number]>
  searchIssues: Answer<[query: string]>
  apply: Answer<[listId: number, planId: number]>
  exportXml: Answer<[listId: number]>
  replacementPreview: Answer<[listId: number, body: ReplacementPreviewPayload]>
  replacementCommit: Answer<[listId: number, body: ReplacementCommitPayload]>
  replacementUndo: Answer<[listId: number, body: ReplacementUndoPayload]>
  /** Shared CBL source search; answer with the items array. */
  discover: Answer<[]>
  /** Adoption preview for one shared CBL source. */
  preview: Answer<[sourceId: number]>
}

/** Error body the native API returns: a plain detail or a coded one. */
export interface ErrorBody {
  detail: string | ErrorDetail
}

/** Coded error detail, with the structured context some codes carry. */
export interface ErrorDetail {
  code: string
  message?: string
  /** Comics on a reading-constraint cycle. */
  path?: object[]
  /** Predecessor changes a save needs the reader to confirm. */
  predecessor_changes?: object[]
}

/** An HTTP error response; reject an answer with it to fail with that status. */
export class HttpFailure {
  constructor(readonly status: number, readonly data: ErrorBody) {}
}

/** Options for {@link installReadingListServer}. */
export interface ReadingListServerOptions {
  /** Owned list IDs that get detail, write, export and replacement routes. */
  listIds?: number[]
  /** Shared CBL source IDs that get an adoption preview route. */
  sourceIds?: number[]
  /** Reading Plan IDs a list can be applied to. */
  planIds?: number[]
}

/** Tests answer the detail route with a CustomCBL payload, recognised by its entries. */
function hasEntries(value: unknown): value is CustomCBL {
  return isObject(value) && 'entries' in value
}

async function respond<T>(answer: () => T | Promise<T>): Promise<LedgerResponse> {
  try {
    return { data: await answer() }
  } catch (error) {
    if (error instanceof HttpFailure) return { status: error.status, data: error.data }
    // A plain Error is a network failure: the request never got an answer.
    throw error
  }
}

/**
 * Install the server double on the app's axios client.
 *
 * @param server - Answer functions, usually `vi.fn()`s reset per test.
 * @param options - IDs that need routes.
 * @returns The transport, for `restore()` and raw request checks.
 */
export function installReadingListServer(
  server: ReadingListServer,
  options: ReadingListServerOptions = {},
): ReadingListTransport {
  const { listIds = [9], sourceIds = [], planIds = [18] } = options
  // The builder also reads the saved reader projection (`…/reader`) for
  // position/eligibility (#6737). Derive it from the detail this double last
  // served for the list, without consuming another `server.get` answer (tests
  // assert exact `get` call counts and sequence `mockResolvedValueOnce`).
  const servedDetails = new Map<number, CustomCBL>()
  const detailWaiters = new Map<number, Array<() => void>>()
  const captureDetail = (id: number, detail: CustomCBL) => {
    servedDetails.set(id, detail)
    for (const resolve of detailWaiters.get(id) ?? []) resolve()
    detailWaiters.delete(id)
  }
  const awaitServedDetail = async (id: number): Promise<CustomCBL | undefined> => {
    if (!servedDetails.has(id)) {
      const signal = new Promise<void>(resolve => {
        detailWaiters.set(id, [...(detailWaiters.get(id) ?? []), resolve])
      })
      const timeout = new Promise<void>(resolve => { setTimeout(resolve, 250) })
      await Promise.race([signal, timeout])
    }
    return servedDetails.get(id)
  }
  const listRoutes = (id: number): HandlerMap => ({
    [`GET /api/v2/reading-lists/${id}`]: async () => respond(async () => {
      const served = await server.get(id)
      if (hasEntries(served)) captureDetail(id, served)
      return served
    }),
    [`GET /api/v2/reading-lists/${id}/reader`]: async () => {
      const detail = await awaitServedDetail(id)
      const entries = (detail?.entries ?? []).map(entry => ({
        ...entry,
        availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
        explanation: null,
      }))
      return { data: { entries } }
    },
    [`PUT /api/v2/reading-lists/${id}`]: request => respond(() => server.update(id, jsonBody<CustomCBLWrite>(request))),
    [`DELETE /api/v2/reading-lists/${id}`]: () => respond(() => server.delete(id)),
    [`GET /api/v2/reading-lists/${id}/export`]: () => respond(() => server.exportXml(id)),
    ...Object.fromEntries(planIds.map(planId => [
      `POST /api/v2/reading-lists/${id}/reading-plans/${planId}/applications`,
      () => respond(() => server.apply(id, planId)),
    ])),
    [`POST /api/v2/reading-lists/${id}/replacements:preview`]: request =>
      respond(() => server.replacementPreview(id, jsonBody<ReplacementPreviewPayload>(request))),
    [`POST /api/v2/reading-lists/${id}/replacements`]: request =>
      respond(() => server.replacementCommit(id, jsonBody<ReplacementCommitPayload>(request))),
    [`POST /api/v2/reading-lists/${id}/replacements:undo`]: request =>
      respond(() => server.replacementUndo(id, jsonBody<ReplacementUndoPayload>(request))),
    // No durable replacement snapshot unless the test serves one.
    [`GET /api/v2/reading-lists/${id}/replacement-snapshots/latest`]: () => ({
      status: 404,
      data: { detail: 'No reversible replacement snapshot' },
    }),
  })
  return installReadingListTransport({
    'GET /api/v2/reading-lists': () => respond(() => server.list()),
    'POST /api/v2/reading-lists': request => respond(() => server.create(jsonBody<CustomCBLWrite>(request))),
    'GET /api/v2/reading-lists/issue-candidates': request =>
      respond(() => server.searchIssues(request.query.q?.[0] ?? '')),
    'GET /api/v2/cblSources': () => respond(async () => ({ items: await server.discover() })),
    ...Object.fromEntries(sourceIds.map(id => [
      `GET /api/v2/cblSources/${id}/adoptionPreview`,
      () => respond(() => server.preview(id)),
    ])),
    ...Object.fromEntries(listIds.flatMap(id => Object.entries(listRoutes(id)))),
  })
}

/** Fresh answer functions for one test file. */
export function readingListServer(): ReadingListServer {
  return {
    list: vi.fn(),
    get: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    delete: vi.fn(),
    searchIssues: vi.fn(),
    apply: vi.fn(),
    exportXml: vi.fn(),
    replacementPreview: vi.fn(),
    replacementCommit: vi.fn(),
    replacementUndo: vi.fn(),
    discover: vi.fn(),
    preview: vi.fn(),
  }
}
