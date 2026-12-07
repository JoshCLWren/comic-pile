/**
 * Synthetic API routes for the issue #4657 recovery journeys (#6160).
 *
 * The recovery endpoints a journey reads are served from one bounded route per
 * installer: each handler owns its endpoints by request path and defers
 * everything else down the Playwright handler chain, so a journey's own stubs
 * and the real authenticated backend stay reachable. Every payload is
 * synthetic — no real title, issue id or account identifier exists here.
 */
import type { Page } from '@playwright/test'
import {
  availableBoundary,
  repairedGraph,
  requestedIds,
  requestedThreadIds,
  syntheticIssueCard,
  SYNTHETIC_SERIES,
  type RecoveryBoundary,
  type RecoveryComicvineIssue,
  type RecoveryComicvineVolume,
  type RecoveryDuplicateGroup,
  type RecoveryDuplicatePreview,
  type RecoveryGraph,
  type RecoveryIssueCard,
  type RecoveryJourneyRequestBody,
  type RecoveryJourneyState,
  type RecoveryMappingPreview,
  type RecoveryRollPoolBody,
  type RecoverySeriesMappingCommitResponse,
  type RecoveryBulkOperation,
  type RollFace,
} from './recoveryJourneyFixtures'

/** Synthetic response envelope: one owned endpoint's status plus body. */
export interface RecoveryJourneyResponse<TBody> {
  readonly status: number
  readonly body: TBody
}

/** Synthetic response body carried by the recovery fixture installers. */
export interface RecoveryJourneyResponseBody {
  readonly evaluator?: string
  readonly threads?: Record<number, RecoveryBoundary>
  readonly items?: RecoveryIssueCard[]
  readonly groups?: RecoveryDuplicateGroup[]
  readonly graph?: RecoveryGraph
  readonly commit?: RecoverySeriesMappingCommitResponse
  readonly reconciliation?: RecoveryDuplicatePreview
  readonly operation?: RecoveryBulkOperation
  readonly pool?: RecoveryRollPoolBody
  readonly applied?: boolean
  readonly removed?: string
  readonly status_after?: string
  readonly status_before?: string
  readonly query?: string
  readonly results?: RecoveryComicvineVolume[]
  readonly total_available?: number
  readonly offset?: number
  readonly limit?: number
  readonly has_more?: boolean
  readonly issue_id?: number
  readonly thread_id?: number
  readonly thread_title?: string
  readonly has_confirmed_identity?: boolean
  readonly comicvine_issue_id?: string | null
  readonly confirmed_mappings?: unknown[]
  readonly candidate_mappings?: unknown[]
  readonly has_unresolved?: boolean
  readonly comicvine_volume_id?: number
  readonly series_name?: string
  readonly issues?: RecoveryComicvineIssue[]
  readonly idempotency_key?: string
  readonly confirmed_issue_ids?: number[]
  readonly already_confirmed_issue_ids?: number[]
  readonly needs_review_issue_ids?: number[]
  readonly hydration_queued_issue_ids?: number[]
  readonly series_mapping?: RecoverySeriesMappingCommitResponse['series_mapping']
  readonly reconciliation_id?: number
  readonly undo_snapshot_id?: number
  readonly merged_issue_ids?: number[]
}

/** Read a JSON request body; non-JSON bodies are not fixture candidates. */
function jsonBody(route: { request: () => { postDataJSON: () => unknown } }): RecoveryJourneyRequestBody | null {
  try {
    const parsed = route.request().postDataJSON() as RecoveryJourneyRequestBody | null
    // SAFETY: the synthetic recovery request contract keeps every field optional.
    return parsed ?? null
  } catch {
    return null
  }
}

export function recoveryResponse(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
): RecoveryJourneyResponse<RecoveryJourneyResponseBody> | null {
  if (path.endsWith('/v2/reading-boundaries') && method === 'POST') {
    const threads: Record<number, RecoveryBoundary> = {}
    for (const threadId of requestedThreadIds(body)) {
      threads[threadId] = state.boundaries[threadId] ?? availableBoundary(threadId)
    }
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: { evaluator: 'enabled', threads },
    }
    return response
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: {
        items: requestedIds(body)
          .map((issueId) => state.cards[issueId])
          .filter((card): card is RecoveryIssueCard => card != null),
      },
    }
    return response
  }
  // The Queue resolves crossover memberships for its rows in one bounded batch.
  // A synthetic thread is not owned by the reader, so the real endpoint answers
  // 404 and the shared browser-health fixture would fail the journey on that
  // expected outcome; the synthetic batch reports no groups instead.
  if (path.endsWith('/v2/reading-order-groups:resolveMemberships') && method === 'POST') {
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = { status: 200, body: {} }
    return response
  }
  if (path.endsWith('/v2/reading-graph') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = { status: 200, body: state.graph }
    return response
  }
  if (path.endsWith('/v2/reading-graph/repairs') && method === 'POST') {
    const confirm = body?.confirm === true
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> =
      confirm == null || confirm === false
        ? {
            status: 200,
            body: {
              applied: false,
              graph: state.graph,
              removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
              status_after: 'ok',
              status_before: state.graph.status ?? 'cycle',
            },
          }
        : (() => {
            state.repairApplies += 1
            state.graph = repairedGraph()
            const applied = {
              applied: true,
              graph: state.graph,
              removed: 'Removed the stored ordering rule that formed the cycle.',
              status_after: 'ok',
              status_before: 'cycle',
            }
            return { status: 200, body: applied }
          })()
    if (confirm !== true) {
      state.repairPreviews += 1
      const previewResponse: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
        status: 200,
        body: {
          applied: false,
          graph: state.graph,
          removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
          status_after: 'ok',
          status_before: state.graph.status ?? 'cycle',
        },
      }
      return previewResponse
    }
    const appliedResponse: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: {
        applied: true,
        graph: state.graph,
        removed: 'Removed the stored ordering rule that formed the cycle.',
        status_after: 'ok',
        status_before: 'cycle',
      },
    }
    return appliedResponse
  }
  if (path.endsWith('/v2/comicvine/search/series') && method === 'GET') {
    const volume = state.comicvineVolume ?? {
      comicvine_volume_id: 77001,
      name: SYNTHETIC_SERIES,
      publisher: 'Synthetic Press',
      start_year: 2024,
      issue_count: 2,
      site_detail_url: null,
      image: null,
    }
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: { query: 'synthetic', results: [volume], total_available: 1, offset: 0, limit: 20, has_more: false },
    }
    return response
  }
  const identityMatch = /\/v2\/comicvine\/issues\/(\d+)\/identity(:confirm)?$/.exec(path)
  if (identityMatch && method === 'GET') {
    const confirmed = state.identityConfirmations > 0
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: {
        issue_id: Number(identityMatch[1]),
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: confirmed,
        comicvine_issue_id: confirmed ? '88001' : null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }
    return response
  }
  if (identityMatch?.[2] != null && method === 'POST') {
    state.identityConfirmations += 1
    // A committed confirmation also updates the batched card projection, the
    // same way the real recovery invalidation refreshes every surface.
    const confirmedIssueId = Number(identityMatch[1])
    const confirmedCard = state.cards[confirmedIssueId]
    if (confirmedCard) {
      state.cards[confirmedIssueId] = {
        ...confirmedCard,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: 88001,
        provider_issue_number: String(confirmedCard.issue_number),
      }
    }
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: {
        issue_id: confirmedIssueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: true,
        comicvine_issue_id: '88001',
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }
    return response
  }
  if (/\/v2\/comicvine\/series\/\d+\/issues$/.test(path) && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: { comicvine_volume_id: 77001, series_name: SYNTHETIC_SERIES, issues: state.comicvineIssues },
    }
    return response
  }
  if (path.endsWith('/v2/seriesMappings:preview') && method === 'POST') {
    const mappingPreview = state.mappingPreview
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: mappingPreview ?? { preview_token: null, scope: { status: 'unavailable' } },
    }
    return response
  }
  if (path.endsWith('/v2/series-mapping-commits') && method === 'POST') {
    const approvedRowIds = body?.approved_row_ids ?? []
    state.seriesMappingCommits.push({ approvedRowIds })
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: {
        idempotency_key: 'synthetic-mapping',
        confirmed_issue_ids: [9101],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [9102],
        hydration_queued_issue_ids: [],
        series_mapping: {
          provider: 'comicvine',
          external_id: '77001',
          status: 'confirmed',
          evidence_source: 'reader',
        },
      },
    }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/detect') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = { status: 200, body: { groups: state.duplicateGroups } }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/preview') && method === 'POST') {
    const decisions = body?.decisions
    const decided = decisions != null && Object.keys(decisions).length > 0
    const preview = state.duplicatePreview
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: preview ? { ...preview, can_apply: decided } : { canonical_issue_id: 0, can_apply: decided },
    }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/apply') && method === 'POST') {
    state.duplicateApplies += 1
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
      status: 200,
      body: { reconciliation_id: 4242, undo_snapshot_id: 777, merged_issue_ids: [] },
    }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/undo') && method === 'POST') {
    state.duplicateUndos += 1
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = { status: 200, body: {} }
    return response
  }
  const operationMatch = /\/v2\/issue-read-operations\/(\d+)(\/undo)?$/.exec(path)
  if (operationMatch) {
    const operationId = Number(operationMatch[1])
    const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
    if (operationMatch[2] != null && method === 'POST') {
      state.bulkUndos += 1
      if (entry) entry.operation.undone_at = new Date().toISOString()
      const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = {
        status: 200,
        body: { operation: entry?.operation ?? { id: operationId }, undone_issue_ids: [], skipped_issue_ids: [] },
      }
      return response
    }
    if (!entry) return null
    const response: RecoveryJourneyResponse<RecoveryJourneyResponseBody> = { status: 200, body: entry.operation }
    return response
  }
  return null
}

export async function installRecoveryJourneyApi(page: Page, state: RecoveryJourneyState): Promise<void> {
  // Terminal handler first so the dispatcher below stays first in the chain:
  // anything no fixture owns still reaches the real authenticated backend.
  await page.route('**/api/**', (route) => route.continue())
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const method = route.request().method()
    const body = method === 'POST' || method === 'PATCH' || method === 'PUT' ? jsonBody(route) : null
    const response = recoveryResponse(state, url.pathname, method, body)
    if (response == null) return route.fallback()
    return route.fulfill({
      status: response.status,
      contentType: 'application/json',
      body: JSON.stringify(response.body),
    })
  })
}

export function rollPoolResponse(
  faces: readonly RollFace[],
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
): RecoveryJourneyResponse<RecoveryRollPoolBody> | null {
  if (path.endsWith('/v2/roll/die-state') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: { die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null },
    }
    return response
  }
  if (path.endsWith('/v2/roll/eligible-issue-ids') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: {
        die: 6,
        thread_ids: faces.map((face) => face.threadId),
        issue_ids: faces.map((face) => face.issueId),
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
      },
    }
    return response
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: {
        items: requestedIds(body)
          .map((issueId) => faces.find((face) => face.issueId === issueId))
          .filter((face): face is RollFace => face != null)
          .map((face) =>
            syntheticIssueCard({
              issueId: face.issueId,
              threadId: face.threadId,
              threadTitle: face.threadTitle,
              issueNumber: face.issueNumber,
            }),
          ),
      },
    }
    return response
  }
  if (path.endsWith('/v2/roll/bootstrap') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: {
        die: 6,
        default_die: 6,
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
        rollable: faces.map((face, index) => ({
          thread: {
            id: face.threadId,
            title: face.threadTitle,
            issues_remaining: 1,
            queue_position: index + 1,
            issue_id: face.issueId,
            issue_number: face.issueNumber,
            next_issue_id: face.issueId,
            next_issue_number: face.issueNumber,
            total_issues: 1,
            reading_progress: null,
            tags: [],
          },
          issue: { id: face.issueId, number: face.issueNumber },
          routes: [],
          overflow_routes_count: 0,
        })),
      },
    }
    return response
  }
  return null
}

/**
 * Bind the Roll resources one eligibility assertion reads.
 *
 * The pool is served from the given faces so the reader is proven to land back
 * on Roll with exactly the comics the recovery action made (or kept) eligible.
 */
export async function installSyntheticRollPool(page: Page, faces: readonly RollFace[]): Promise<void> {
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const method = route.request().method()
    const body = method === 'POST' ? jsonBody(route) : null
    const response = rollPoolResponse(faces, url.pathname, method, body)
    if (response == null) return route.fallback()
    return route.fulfill({
      status: response.status,
      contentType: 'application/json',
      body: JSON.stringify(response.body),
    })
  })
}
