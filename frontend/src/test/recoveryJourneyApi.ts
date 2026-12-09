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
  type RecoveryJourneyRequestBody,
  type RecoveryJourneyState,
  type RecoveryIssueCard,
  type RecoveryMappingPreview,
  type RollFace,
} from './recoveryJourneyFixtures'

/** Route surface the synthetic installers read recovery request bodies from. */
interface RecoveryJourneyRouteRequest {
  postDataJSON: () => RecoveryJourneyRequestBody | null
}

interface RecoveryJourneyRoute {
  request: () => RecoveryJourneyRouteRequest
}

/** Read a JSON recovery request body; non-JSON bodies are not fixture candidates. */
function jsonBody(route: RecoveryJourneyRoute): RecoveryJourneyRequestBody | null {
  try {
    const parsed = route.request().postDataJSON()
    // SAFETY: the synthetic recovery request contract keeps every field optional.
    return parsed ?? null
  } catch {
    return null
  }
}

/** Synthetic response for one recovery endpoint, or null when not owned here. */
function recoveryResponse(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
): { status: number; body: unknown } | null {
  if (path.endsWith('/v2/reading-boundaries') && method === 'POST') {
    const threads: Record<number, RecoveryBoundary> = {}
    for (const threadId of requestedThreadIds(body)) {
      threads[threadId] = state.boundaries[threadId] ?? availableBoundary(threadId)
    }
    return { status: 200, body: { evaluator: 'enabled', threads } }
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    return {
      status: 200,
      body: { items: requestedIds(body).map((issueId) => state.cards[issueId]).filter((card): card is RecoveryIssueCard => card != null) },
    }
  }
  // The Queue resolves crossover memberships for its rows in one bounded batch.
  // A synthetic thread is not owned by the reader, so the real endpoint answers
  // 404 and the shared browser-health fixture would fail the journey on that
  // expected outcome; the synthetic batch reports no groups instead.
  if (path.endsWith('/v2/reading-order-groups:resolveMemberships') && method === 'POST') {
    return { status: 200, body: {} }
  }
  if (path.endsWith('/v2/reading-graph') && method === 'GET') {
    return { status: 200, body: state.graph }
  }
  if (path.endsWith('/v2/reading-graph/repairs') && method === 'POST') {
    const confirm = body?.confirm === true
    if (!confirm) {
      state.repairPreviews += 1
      return {
        status: 200,
        body: {
          applied: false,
          graph: state.graph,
          removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
          status_after: 'ok',
          status_before: state.graph.status ?? 'cycle',
        },
      }
    }
    state.repairApplies += 1
    state.graph = repairedGraph()
    return {
      status: 200,
      body: {
        applied: true,
        graph: state.graph,
        removed: 'Removed the stored ordering rule that formed the cycle.',
        status_after: 'ok',
        status_before: 'cycle',
      },
    }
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
    return {
      status: 200,
      body: { query: 'synthetic', results: [volume], total_available: 1, offset: 0, limit: 20, has_more: false },
    }
  }
  const identityMatch = /\/v2\/comicvine\/issues\/(\d+)\/identity(:confirm)?$/.exec(path)
  if (identityMatch && method === 'GET') {
    const confirmed = state.identityConfirmations > 0
    return {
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
    return {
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
  }
  if (/\/v2\/comicvine\/series\/\d+\/issues$/.test(path) && method === 'GET') {
    return {
      status: 200,
      body: { comicvine_volume_id: 77001, series_name: SYNTHETIC_SERIES, issues: state.comicvineIssues },
    }
  }
  if (path.endsWith('/v2/seriesMappings:preview') && method === 'POST') {
    const mappingPreview: RecoveryMappingPreview = state.mappingPreview ?? {
      preview_token: null,
      scope: { status: 'unavailable', scope_key: 'synthetic', origin_issue_id: 0, series_label: SYNTHETIC_SERIES, basis: null },
      provider_series: { id: '77001', name: SYNTHETIC_SERIES, publisher: 'Synthetic Press', start_year: 2024, count_of_issues: 1, site_detail_url: null, image: null },
      counts: { already_confirmed: 0, safe_exact_match: 0, needs_review_ambiguous: 0, needs_review_conflict: 0, unresolved: 0, excluded_special: 0 },
      rows: [],
      issued_at: 0,
      expires_at: null,
    }
    return { status: 200, body: mappingPreview }
  }
  if (path.endsWith('/v2/series-mapping-commits') && method === 'POST') {
    const approvedRowIds = [...(body?.approved_row_ids ?? [])]
    state.seriesMappingCommits.push({ approvedRowIds })
    return {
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
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/detect') && method === 'GET') {
    return { status: 200, body: { groups: state.duplicateGroups } }
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/preview') && method === 'POST') {
    // The reader's explicit reviewed choices are what make the resolution
    // applicable, so the reported decision set drives the apply affordance.
    const decisions = body?.decisions
    const decided = decisions != null && Object.keys(decisions).length > 0
    const preview = state.duplicatePreview
    return { status: 200, body: preview ? { ...preview, can_apply: decided } : { can_apply: decided } }
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/apply') && method === 'POST') {
    state.duplicateApplies += 1
    return { status: 200, body: { reconciliation_id: 4242, undo_snapshot_id: 777, merged_issue_ids: [] } }
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/undo') && method === 'POST') {
    state.duplicateUndos += 1
    return { status: 200, body: {} }
  }
  const operationMatch = /\/v2\/issue-read-operations\/(\d+)(\/undo)?$/.exec(path)
  if (operationMatch) {
    const operationId = Number(operationMatch[1])
    const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
    if (operationMatch[2] != null && method === 'POST') {
      state.bulkUndos += 1
      if (entry) entry.operation.undone_at = new Date().toISOString()
      return {
        status: 200,
        body: {
          operation: entry?.operation ?? { id: operationId },
          undone_issue_ids: [],
          skipped_issue_ids: [],
        },
      }
    }
    if (!entry) return { status: 404, body: {} }
    return { status: 200, body: entry.operation }
  }
  return null
}

/**
 * Bind the synthetic recovery endpoints one journey reads.
 *
 * One bounded route serves every owned endpoint by request path and defers the
 * rest down the handler chain, so a journey's own stubs and the real backend
 * stay reachable. Data never leaves this process: every payload is synthetic.
 */
export async function installRecoveryJourneyApi(
  page: Page,
  state: RecoveryJourneyState,
): Promise<void> {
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

/** Synthetic response for one Roll resource, or null when not owned here. */
function rollPoolResponse(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
): { status: number; body: unknown } | null {
  if (path.endsWith('/v2/roll/die-state') && method === 'GET') {
    return {
      status: 200,
      body: { die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null },
    }
  }
  if (path.endsWith('/v2/roll/eligible-issue-ids') && method === 'GET') {
    const threadIds: number[] = []
    const issueIds: number[] = []
    for (const [threadId, boundary] of Object.entries(state.boundaries)) {
      threadIds.push(Number(threadId))
      if (boundary.state === 'available') {
        issueIds.push(Number(threadId))
      }
    }
    return {
      status: 200,
      body: {
        die: 6,
        thread_ids: threadIds,
        issue_ids: issueIds,
        pool_reason: issueIds.length > 0 ? 'ready' : 'empty',
      },
    }
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    return {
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
  }
  if (path.endsWith('/v2/roll/bootstrap') && method === 'GET') {
    return {
      status: 200,
      body: {
        session_id: 1,
        user_id: 1,
        current_die: 6,
        manual_die: null,
        pending_thread_id: null,
        last_rolled_result: null,
        session_mode: 'warm',
        active_thread: null,
        bandwidth: null,
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
        last_read: null,
        snoozed_threads: [],
        snoozed_count: 0,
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
  }
  return null
}

/**
 * Bind the Roll resources one eligibility assertion reads.
 *
 * The pool is derived from `state.boundaries` (already maintained by the
 * journeys) so eligibility is driven by the real recovery logic, not by
 * synthetic fixture data. The reader is proven to land back on Roll with the
 * correct Roll eligibility.
 */
export async function installSyntheticRollPool(page: Page, state: RecoveryJourneyState): Promise<void> {
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const method = route.request().method()
    const body = method === 'POST' ? jsonBody(route) : null
    const response = rollPoolResponse(state, url.pathname, method, body)
    if (response == null) return route.fallback()
    return route.fulfill({
      status: response.status,
      contentType: 'application/json',
      body: JSON.stringify(response.body),
    })
  })
}
