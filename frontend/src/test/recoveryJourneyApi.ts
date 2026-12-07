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
  repairedGraphShape,
  requestedIds,
  requestedThreadIds,
  syntheticIssueCard,
  SYNTHETIC_SERIES,
  type RecoveryJourneyState,
  type RollFace,
} from './recoveryJourneyFixtures'

 * Bind one bounded synthetic route per recovery endpoint.
 *
 * Routes are registered most-specific-last so Playwright's reverse-order
 * matching keeps the undo sub-paths ahead of their parent collection routes.
 */
export async function installRecoveryJourneyApi(
  page: Page,
  state: RecoveryJourneyState,
): Promise<void> {
  await page.route('**/api/v2/reading-boundaries**', async (route) => {
    if (route.request().method() !== 'POST') return route.continue()
    const threads: Record<string, unknown> = {}
    for (const threadId of requestedThreadIds(route.request().postDataJSON())) {
      threads[String(threadId)] = state.boundaries[threadId] ?? availableBoundary(threadId)
    }
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ evaluator: 'enabled', threads }) })
  })

  await page.route('**/api/v2/issues/cards**', async (route) => {
    if (route.request().method() !== 'POST') return route.continue()
    const items = requestedIds(route.request().postDataJSON()).map((issueId) => state.cards[issueId]).filter(Boolean)
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items }) })
  })

  await page.route('**/api/v2/reading-graph**', async (route) => {
    if (route.request().method() !== 'GET') return route.continue()
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(state.graph) })
  })

  await page.route('**/api/v2/reading-graph/repairs**', async (route) => {
    const body = route.request().postDataJSON() as { confirm?: boolean }
    if (body.confirm !== true) {
      state.repairPreviews += 1
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          applied: false,
          graph: state.graph,
          removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
          status_after: 'ok',
          status_before: state.graph.status ?? 'cycle',
        }),
      })
    }
    state.repairApplies += 1
    state.graph = repairedGraph()
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        applied: true,
        graph: state.graph,
        removed: 'Removed the stored ordering rule that formed the cycle.',
        status_after: 'ok',
        status_before: 'cycle',
      }),
    })
  })

  await page.route('**/api/v2/comicvine/search/series**', async (route) => {
    const volume = state.comicvineVolume ?? {
      comicvine_volume_id: 77001,
      name: SYNTHETIC_SERIES,
      publisher: 'Synthetic Press',
      start_year: 2024,
      issue_count: 2,
      site_detail_url: null,
      image_url: null,
    }
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ query: 'synthetic', results: [volume], total_available: 1, offset: 0, limit: 20, has_more: false }),
    })
  })

  await page.route('**/api/v2/comicvine/issues/*/identity', async (route) => {
    const confirmed = state.identityConfirmations > 0
    const issueId = Number(new URL(route.request().url()).pathname.split('/').slice(-2)[0])
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        issue_id: issueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: confirmed,
        comicvine_issue_id: confirmed ? '88001' : null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      }),
    })
  })

  await page.route('**/api/v2/comicvine/series/*/issues**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        comicvine_volume_id: 77001,
        series_name: SYNTHETIC_SERIES,
        issues: state.comicvineIssues,
      }),
    }),
  )

  await page.route('**/api/v2/comicvine/issues/*/identity:confirm**', async (route) => {
    state.identityConfirmations += 1
    const issueId = Number(new URL(route.request().url()).pathname.split('/').slice(-2)[0])
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        issue_id: issueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: true,
        comicvine_issue_id: '88001',
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      }),
    })
  })

  await page.route('**/api/v2/seriesMappings:preview**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(state.mappingPreview ?? { preview_token: null, scope: { status: 'unavailable' } }),
    }),
  )

  await page.route('**/api/v2/series-mapping-commits**', async (route) => {
    const body = route.request().postDataJSON() as { approved_row_ids?: unknown }
    const approvedRowIds = Array.isArray(body.approved_row_ids)
      ? body.approved_row_ids.filter((id): id is string => typeof id === 'string')
      : []
    state.seriesMappingCommits.push({ approvedRowIds })
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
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
      }),
    })
  })

  await page.route('**/api/v2/issue-duplicate-reconciliation/detect**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ groups: state.duplicateGroups }),
    }),
  )

  await page.route('**/api/v2/issue-duplicate-reconciliation/preview**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(state.duplicatePreview ?? { can_apply: false, warnings: [], actions: [] }),
    }),
  )

  await page.route('**/api/v2/issue-duplicate-reconciliation/apply**', async (route) => {
    state.duplicateApplies += 1
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ reconciliation_id: 4242, undo_snapshot_id: 777, merged_issue_ids: [] }),
    })
  })

  await page.route('**/api/v2/issue-duplicate-reconciliation/undo**', async (route) => {
    state.duplicateUndos += 1
    return route.fulfill({ status: 200, contentType: 'application/json', body: '{}' })
  })

  await page.route('**/api/v2/issue-read-operations/**', async (route) => {
    const match = /\/issue-read-operations\/(\d+)(\/undo)?$/.exec(new URL(route.request().url()).pathname)
    const operationId = match ? Number(match[1]) : null
    if (match?.[2] != null && route.request().method() === 'POST') {
      state.bulkUndos += 1
      const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
      if (entry) entry.operation.undone_at = new Date().toISOString()
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          operation: entry?.operation ?? { id: operationId },
          undone_issue_ids: [],
          skipped_issue_ids: [],
        }),
      })
    }
    const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
    if (!entry) return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' })
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(entry.operation) })
  })
}

/**
 * Bind the Roll resources one eligibility assertion reads.
 *
 * The pool is served from the given faces so the reader is proven to land back
 * on Roll with exactly the comics the recovery action made (or kept) eligible.
 */
export async function installSyntheticRollPool(page: Page, faces: readonly RollFace[]): Promise<void> {
  await page.route('**/api/v2/roll/die-state**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null }),
    }),
  )
  await page.route('**/api/v2/roll/eligible-issue-ids**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        die: 6,
        thread_ids: faces.map((face) => face.threadId),
        issue_ids: faces.map((face) => face.issueId),
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
      }),
    }),
  )
  await page.route('**/api/v2/issues/cards**', async (route) => {
    const items = requestedIds(route.request().postDataJSON())
      .map((issueId) => faces.find((face) => face.issueId === issueId))
      .filter((face): face is RollFace => face != null)
      .map((face) =>
        syntheticIssueCard({
          issueId: face.issueId,
          threadId: face.threadId,
          threadTitle: face.threadTitle,
          issueNumber: face.issueNumber,
        }),
      )
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items }) })
  })
  await page.route('**/api/v2/roll/bootstrap**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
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
      }),
    }),
  )
}

